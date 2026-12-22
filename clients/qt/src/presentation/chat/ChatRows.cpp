#include "presentation/chat/SessionChat.hpp"
#include "presentation/chat/ChatItem.hpp"
#include "presentation/AgentLauncherModel.hpp"
#include "presentation/chat/ChatWords.hpp"
#include "presentation/SessionCatalogModel.hpp"

#include <QDateTime>
#include <QLocale>

#include <algorithm>
#include <utility>

using namespace Qt::StringLiterals;

namespace kodosi {
using namespace chat;
namespace {
constexpr qsizetype mostChangeLines = 40;
constexpr qsizetype mostAskLines = 14;
QVariantList shownPictures(const QJsonValue& pictures, const QString& place, const QString& words = {})
{
    QVariantList shown;
    const auto list = pictures.toArray();
    for (qsizetype index = 0; index < list.size(); ++index) {
        const auto picture = list.at(index).toObject();
        shown.append(QVariantMap { { u"id"_s, place + u'/' + QString::number(index) },
            { u"name"_s, text(picture, "name") },
            { u"width"_s, picture.value(u"width"_s).toInt() },
            { u"height"_s, picture.value(u"height"_s).toInt() },
            { u"text"_s, words } });
    }
    return shown;
}

void appendPictures(QVariantList& list, QSet<QString>& seen, const QVariantList& pictures)
{
    for (const auto& picture : pictures) {
        const auto name = picture.toMap().value(u"name"_s).toString();
        if (name.isEmpty() || seen.contains(name))
            continue;
        seen.insert(name);
        list.append(picture);
    }
}

QString peerSession(const QJsonArray& peers, const QString& name, const QJsonValue& id = {})
{
    QString unique;
    for (const auto& entry : peers) {
        const auto peer = entry.toObject();
        const auto terminal = text(peer, "terminal");
        if (!id.isNull() && !id.isUndefined()) {
            if (id == terminal)
                return terminal;
        } else if (!name.isEmpty() && name.compare(text(peer, "name"), Qt::CaseInsensitive) == 0) {
            if (!unique.isEmpty())
                return {};
            unique = terminal;
        }
    }
    return unique;
}

QStringList fileNames(const QJsonObject& message)
{
    QStringList names;
    for (const auto& file : message.value(u"files"_s).toArray())
        names.append(text(file.toObject(), "name"));
    return names;
}

qint64 at(const QJsonObject& item)
{
    return static_cast<qint64>(item.value(u"at"_s).toDouble());
}

QString indicator(const QJsonObject& tool)
{
    const auto state = text(tool, "state");
    bool failed = state == "failed"_L1;
    if (state == "asking"_L1)
        return u"question"_s;
    if (text(tool, "kind") == "agent"_L1) {
        for (const auto& child : tool.value(u"detail"_s).toObject().value(u"children"_s).toArray()) {
            const auto childState = text(child.toObject(), "state");
            if (childState == "asking"_L1)
                return u"question"_s;
            failed |= childState == "failed"_L1;
        }
    }
    return failed ? u"failed"_s : QString {};
}

struct Row {
    QString id;
    QString kind;
    qint64 at = 0;
    QJsonObject item;
    QList<QJsonObject> work;
    QJsonObject trail;
    QString text;
    bool live = false;
    QJsonObject close;

    [[nodiscard]] bool agents() const
    {
        if (kind == "person"_L1)
            return false;
        if (kind == "note"_L1)
            return text != "compacted"_L1 && text != "reverted"_L1;
        return true;
    }
};

QList<Row> rows(const QList<QJsonObject>& items, const QJsonArray& plan)
{
    QList<Row> rows;
    rows.reserve(plan.size());
    for (const auto& value : plan) {
        const auto line = value.toObject();
        const auto index = line.value(u"item"_s).toInt(-1);
        if (index < 0 || index >= items.size())
            continue;
        const auto& item = items.at(index);
        auto& row = rows.emplaceBack();
        row.id = text(item, "id");
        row.at = at(item);
        row.kind = kindOf(item);
        row.item = item;
        row.live = line.value(u"live"_s).toBool();
        row.close = line.value(u"end"_s).toObject();
        row.trail = line.value(u"work"_s).toObject();
        if (!row.trail.isEmpty() || row.kind == "sources"_L1) {
            QList<QJsonObject> members { item };
            for (const auto& span : line.value(u"rest"_s).toArray()) {
                const auto first = span.toObject().value(u"start"_s).toInt(-1);
                const auto end = span.toObject().value(u"end"_s).toInt(-1);
                if (first > index && first < end && end <= items.size())
                    members.append(items.sliced(first, end - first));
            }
            if (!row.trail.isEmpty()) {
                row.kind = u"work"_s;
                row.id.prepend(u"work."_s);
                row.work = std::move(members);
            } else {
                QJsonArray sources;
                for (const auto& member : std::as_const(members)) {
                    for (const auto& source : body(member).value(u"sources"_s).toArray())
                        sources.append(source);
                }
                auto content = body(item);
                content.insert(u"sources"_s, sources);
                row.item.insert(u"body"_s, content);
            }
        } else if (row.kind == "note"_L1) {
            row.text = text(body(item).value(u"note"_s).toObject(), "kind");
        } else if (row.kind == "text"_L1 || row.kind == "tool"_L1) {
            const auto plan = row.kind == "tool"_L1;
            row.text = text(plan ? toolOf(item).value(u"detail"_s).toObject() : body(item), "text");
            row.kind = plan ? u"plan"_s : u"answer"_s;
        }
        if (row.close.value(u"separate"_s).toBool()) {
            if (row.kind != "turn"_L1)
                row.id.prepend(u"foot."_s);
            row.kind = u"end"_s;
        }
    }
    return rows;
}

// The whole trail and each folded range use the same totals and preview limit.
// Distinct files can have the same display name.
struct FileChanges {
    QHash<QString, qsizetype> offsets;
    QVariantList files;
    QString first;
    qint64 added = 0;
    qint64 removed = 0;

    void add(const QString& step, const QVariantList& entries)
    {
        if (first.isEmpty())
            first = step;
        for (qsizetype i = 0; i < entries.size(); ++i) {
            auto file = entries.at(i).toMap();
            const auto path = file.value(u"path"_s).toString();
            const auto plus = file.value(u"added"_s).toLongLong();
            const auto minus = file.value(u"removed"_s).toLongLong();
            added += plus;
            removed += minus;
            const auto found = offsets.constFind(path);
            if (found == offsets.cend()) {
                const auto display = file.take(u"display"_s).toString();
                const auto trimmed = QStringView(display).sliced(display.startsWith(u'/') ? 1 : 0);
                file.insert(u"id"_s, entries.size() == 1 ? step : step + u'.' + QString::number(i));
                file.insert(u"path"_s, display);
                file.insert(u"topDir"_s, trimmed.first(trimmed.indexOf(u'/') + 1).toString());
                offsets.insert(path, files.size());
                files.append(file);
                continue;
            }
            auto merged = files.at(*found).toMap();
            auto lines = merged.value(u"lines"_s).toList();
            const auto more = file.value(u"lines"_s).toList();
            const auto room = mostChangeLines - lines.size();
            lines.append(more.first(std::min(room, more.size())));
            merged.insert(u"lines"_s, lines);
            if (more.size() > room || file.value(u"more"_s).toBool())
                merged.insert(u"more"_s, true);
            merged.insert(u"added"_s, merged.value(u"added"_s).toLongLong() + plus);
            merged.insert(u"removed"_s, merged.value(u"removed"_s).toLongLong() + minus);
            files[*found] = merged;
        }
    }
};

bool mono(const QString& kind)
{
    static const QSet<QString> code { u"command"_s, u"read"_s, u"edit"_s,
        u"write"_s, u"search"_s };
    return code.contains(kind);
}

QVariantList changeLines(const QJsonArray& lines, qsizetype most)
{
    QVariantList shaped;
    for (qsizetype index = 0; index < std::min(lines.size(), most); ++index) {
        const auto line = lines.at(index).toObject();
        shaped.append(QVariantMap { { u"sign"_s, text(line, "sign") }, { u"text"_s, text(line, "text") } });
    }
    return shaped;
}

std::pair<QString, bool> offer(const QJsonObject& always)
{
    const auto kind = text(always, "kind");
    if (kind == "rule"_L1)
        return { text(always, "text"), true };
    if (kind == "mode"_L1)
        return { ChatWords::mode(text(always, "mode")), false };
    return {};
}

QString planLabel(const QString& choice)
{
    if (choice == "go"_L1)
        return SessionChat::tr("Approve");
    if (choice == "ask"_L1)
        return SessionChat::tr("Approve, and ask before each change");
    if (choice == "edits"_L1)
        return SessionChat::tr("Approve, and allow its edits");
    if (choice == "auto"_L1)
        return SessionChat::tr("Approve, and use the safety check");
    if (choice == "alone"_L1)
        return SessionChat::tr("Approve, and ask nothing");
    if (choice == "helpers"_L1)
        return SessionChat::tr("Approve, and let helpers work alone");
    if (choice == "leave"_L1)
        return SessionChat::tr("Leave plan mode");
    return {};
}

void insertClose(QVariantMap& line, const QJsonObject& close)
{
    const auto ms = close.value(u"ms"_s).toInteger();
    line.insert({ { u"end"_s, text(close, "how") },
        { u"worked"_s, ms > 0 ? SessionChat::tr("worked for %1").arg(ChatWords::duration(ms)) : QString {} } });
}

void insertMentions(QVariantMap& shown, const QJsonObject& said, const QJsonArray& peers)
{
    QVariantList targets;
    for (const auto& entry : said.value(u"mentions"_s).toArray()) {
        const auto mention = entry.toObject();
        const auto name = text(mention, "name");
        targets.append(QVariantMap { { u"id"_s, peerSession(peers, name) },
            { u"name"_s, name }, { u"kind"_s, u"terminal"_s },
            { u"program"_s, text(mention, "agent") } });
    }
    shown.insert(u"mentions"_s, targets);
    if (said.value(u"handoff"_s).isObject())
        shown.insert(u"handoff"_s, said.value(u"handoff"_s).toObject().toVariantMap());
}

}

void SessionChat::flushText()
{
    for (auto [id, written] : m_written.asKeyValueRange()) {
        if (!std::exchange(written.pending, false))
            continue;
        const auto* item = m_chat->lastItem(id);
        if (!item)
            continue;
        auto line = m_thread.value(written.line).toMap();
        if (written.entry >= 0) {
            auto entries = line.value(u"railEntries"_s).toList();
            entries[written.entry] = step(*item);
            line.insert(u"railEntries"_s, entries);
        } else {
            const auto values = kindOf(*item) == "tool"_L1 ? toolOf(*item).value(u"detail"_s).toObject() : body(*item);
            const auto words = text(values, "text");
            line.insert(u"text"_s, words);
            if (written.prose)
                showProse(id, words);
        }
        m_thread.setValue(written.line, line);
    }
}

KeyedListModel* SessionChat::showProse(const QString& id, const QString& words)
{
    return m_thread.show(id, words, text(m_chat->facts, "folder"), m_shownFiles);
}

ChatProse::Lines SessionChat::said(const QString& id, const QString& text)
{
    if (text.isEmpty())
        return {};
    const auto folder = chat::text(m_chat->facts, "folder");
    auto& kept = m_summaries[id];
    if (kept.said != text || kept.folder != folder || kept.shown != m_shownFiles || kept.lines.rich.isEmpty()) {
        kept.said = text;
        kept.folder = folder;
        kept.shown = m_shownFiles;
        kept.lines = ChatProse::lines(text, folder, m_shownFiles);
    }
    return kept.lines;
}

void SessionChat::showFiles(const QStringList& paths)
{
    if (m_shownFiles == paths)
        return;
    m_shownFiles = paths;
    if (m_chat) {
        if (asking())
            refreshQuestion();
        shape();
    }
}

QString SessionChat::nowWords() const
{
    const auto kind = text(m_chat->now, "kind");
    if (kind == "writing"_L1)
        return tr("writing");
    if (kind == "waiting"_L1)
        return tr("waiting");
    if (kind == "retrying"_L1)
        return tr("retrying");
    if (kind == "compacting"_L1)
        return tr("compacting");
    if (kind == "tool"_L1) {
        const auto id = text(m_chat->now, "item");
        for (auto index = m_chat->items.size() - 1; index >= 0; --index) {
            const auto& item = m_chat->items.at(index);
            if (text(item, "id") == id && kindOf(item) == "tool"_L1)
                return text(toolOf(item), "words");
        }
    }
    return tr("thinking");
}

QVariantMap SessionChat::step(const QJsonObject& item)
{
    const auto id = text(item, "id");
    const auto tool = toolOf(item);
    const auto kind = text(tool, "kind");
    const auto target = text(tool, "target");
    const auto detail = tool.value(u"detail"_s).toObject();
    const auto shape = detailKind(tool);
    QVariantMap shown { { u"kind"_s, shape } };
    bool opens = false;
    if (shape == "command"_L1) {
        const auto command = text(detail, "command");
        const auto output = text(detail, "output");
        const auto background = detail.value(u"background"_s).toBool();
        shown.insert({ { u"command"_s, command }, { u"output"_s, output },
            { u"background"_s, background },
            { u"code"_s, command != target || !output.isEmpty() } });
        opens = !output.isEmpty() || background || command != target;
    } else if (shape == "change"_L1) {
        QVariantList shapedFiles;
        for (const auto& fileVal : detail.value(u"files"_s).toArray()) {
            const auto fileObj = fileVal.toObject();
            const auto filePath = text(fileObj, "path");
            const auto fileLines = fileObj.value(u"lines"_s).toArray();
            shapedFiles.append(QVariantMap {
                { u"path"_s, filePath },
                { u"display"_s, fileObj.value(u"display"_s).toString(filePath) },
                { u"name"_s, SessionCatalogModel::folderName(filePath) },
                { u"added"_s, fileObj.value(u"added"_s).toInt() },
                { u"removed"_s, fileObj.value(u"removed"_s).toInt() },
                { u"lines"_s, changeLines(fileLines, mostChangeLines) },
                { u"more"_s, fileLines.size() > mostChangeLines },
            });
        }
        shown.insert(u"files"_s, shapedFiles);
        opens = true;
    } else if (shape == "output"_L1) {
        shown.insert(u"text"_s, text(detail, "text"));
        opens = !text(detail, "text").isEmpty();
    } else if (shape == "mcp"_L1) {
        shown = detail.toVariantMap();
        if (detail.value(u"ms"_s).isDouble()) {
            const auto ms = static_cast<qint64>(detail.value(u"ms"_s).toDouble());
            shown.insert(u"duration"_s, ms >= 1000 ? ChatWords::duration(ms) : u"%1 ms"_s.arg(ms));
        }
        opens = true;
    } else if (shape == "question"_L1) {
        const auto questions = detail.value(u"questions"_s).toArray();
        const auto given = detail.value(u"answers"_s).toArray();
        QVariantList pairs;
        for (qsizetype index = 0; index < questions.size(); ++index)
            pairs.append(QVariantMap { { u"question"_s, text(questions.at(index).toObject(), "question") },
                { u"answer"_s, index < given.size() ? given.at(index).toString() : QString {} } });
        shown.insert(u"pairs"_s, pairs);
        opens = !questions.isEmpty();
    } else if (shape == "plan"_L1) {
        shown.insert(u"blocks"_s, showProse(id + u".plan"_s, text(detail, "text"))->values());
        opens = true;
    } else if (shape == "agent"_L1) {
        const auto doing = detail.value(u"doing"_s).toObject();
        shown.insert({ { u"name"_s, text(detail, "name") },
            { u"steps"_s, detail.value(u"steps"_s).toInt() },
            { u"doing"_s, doing.isEmpty() ? QString {} : text(doing, "target") },
            { u"doingIcon"_s, doing.isEmpty() ? QString {} : ChatWords::icon(text(doing, "kind")) },
            { u"said"_s, said(id + u".said"_s, text(detail, "said")).rich },
            { u"children"_s, detail.value(u"children"_s).toArray().toVariantList() } });
        opens = true;
    }
    const auto caption = text(tool, "caption");
    auto pictures = shownPictures(tool.value(u"pictures"_s), id, caption);
    QString reference;
    if (!caption.isEmpty() && text(tool, "state") == "done"_L1
        && std::ranges::all_of(pictures, [](const QVariant& picture) {
               return picture.toMap().value(u"name"_s).toString().isEmpty();
           })) {
        pictures.clear();
        reference = caption;
    }
    QVariantMap entry { { u"kind"_s, u"step"_s },
        { u"id"_s, id }, { u"tool"_s, kind },
        { u"icon"_s, ChatWords::icon(kind) }, { u"words"_s, text(tool, "words") },
        { u"mono"_s, mono(kind) }, { u"open"_s, activeTool(tool) },
        { u"state"_s, text(tool, "state") }, { u"name"_s, text(tool, "name") },
        { u"target"_s, target }, { u"opens"_s, opens || !pictures.isEmpty() },
        { u"detail"_s, shown }, { u"pictures"_s, pictures },
        { u"pictureReference"_s, reference } };
    const auto ind = indicator(tool);
    if (!ind.isEmpty())
        entry.insert(u"indicator"_s, ind);
    return entry;
}

QVariantMap SessionChat::shapedAsk(const QJsonObject& ask)
{
    const auto values = ask.value(u"body"_s).toObject();
    const auto kind = text(values, "kind");
    QVariantMap shaped { { u"id"_s, text(ask, "id") }, { u"kind"_s, kind },
        { u"version"_s, m_askVersion } };
    if (kind == "permission"_L1) {
        const auto tool = values.value(u"tool"_s).toObject();
        const auto target = text(tool, "target");
        const auto detail = tool.value(u"detail"_s).toObject();
        const auto command = detailKind(tool) == "command"_L1 ? text(detail, "command") : QString {};
        const auto permission = values.value(u"always"_s).toObject();
        const auto [always, code] = offer(permission);
        QVariantList lines;
        for (const auto& file : detail.value(u"files"_s).toArray()) {
            lines.append(changeLines(file.toObject().value(u"lines"_s).toArray(), mostAskLines - lines.size()));
            if (lines.size() == mostAskLines)
                break;
        }
        shaped.insert({ { u"icon"_s, ChatWords::icon(text(tool, "kind")) },
            { u"name"_s, text(tool, "name") },
            { u"title"_s, target.isEmpty() ? text(tool, "name") : target },
            { u"command"_s, command },
            { u"lines"_s, lines },
            { u"always"_s, always }, { u"alwaysCode"_s, code },
            { u"sessionOnly"_s, permission.value(u"session"_s).toBool() },
            { u"helper"_s, text(values, "helper") } });
    } else if (kind == "question"_L1) {
        const auto questions = values.value(u"questions"_s).toArray();
        QVariantList shapedQuestions;
        QStringList topics;
        for (const auto& value : questions) {
            const auto question = value.toObject();
            if (!text(question, "header").isEmpty())
                topics.append(text(question, "header"));
            QVariantList options;
            for (const auto& option : question.value(u"options"_s).toArray())
                options.append(QVariantMap { { u"label"_s, text(option.toObject(), "label") },
                    { u"description"_s, text(option.toObject(), "description") } });
            shapedQuestions.append(QVariantMap { { u"question"_s, text(question, "question") },
                { u"multiple"_s, question.value(u"multiple"_s).toBool() },
                { u"optional"_s, question.value(u"optional"_s).toBool() },
                { u"options"_s, options } });
        }
        shaped.insert({ { u"questions"_s, shapedQuestions },
            { u"topics"_s, topics.join(u" · "_s) },
            { u"direct"_s, questions.size() == 1
                    && !questions.first().toObject().value(u"optional"_s).toBool()
                    && !questions.first().toObject().value(u"multiple"_s).toBool() } });
    } else if (kind == "plan"_L1) {
        QVariantList choices;
        for (const auto& choice : values.value(u"choices"_s).toArray())
            choices.append(QVariantMap { { u"choice"_s, choice.toString() },
                { u"label"_s, planLabel(choice.toString()) } });
        shaped.insert({ { u"blocks"_s, showProse(text(ask, "id") + u".ask"_s, text(values, "text"))->values() },
            { u"choices"_s, choices } });
    }
    return shaped;
}

QVariantMap SessionChat::shapedFacts() const
{
    const auto& facts = m_chat->facts;
    QVariantMap shaped { { u"agent"_s, text(facts, "agent") }, { u"model"_s, text(facts, "model") },
        { u"effort"_s, text(facts, "effort") },
        { u"background"_s, facts.value(u"background"_s).toInt() } };
    const auto mode = text(facts, "mode");
    shaped.insert({ { u"mode"_s, mode }, { u"modeLabel"_s, ChatWords::mode(mode) },
        { u"modeIcon"_s, ChatWords::modeIcon(mode) } });
    const auto context = facts.value(u"context"_s).toObject();
    if (!context.isEmpty()) {
        shaped.insert({ { u"context"_s, context.value(u"used"_s).toInt() },
            { u"contextLevel"_s, context.value(u"level"_s).toString() } });
        const QLocale locale;
        shaped.insert(u"tokens"_s, tr("%1 of %2 tokens")
                .arg(locale.toString(static_cast<qint64>(context.value(u"tokens"_s).toDouble())),
                    locale.toString(static_cast<qint64>(context.value(u"window"_s).toDouble()))));
    }
    QVariantList limits;
    for (const auto& limit : facts.value(u"limits"_s).toArray())
        limits.append(AgentLauncherModel::describedLimit(limit.toObject().toVariantMap()));
    shaped.insert(u"limits"_s, limits);
    shaped.insert(u"limit"_s, AgentLauncherModel::nearestLimit(limits, {}));
    const auto cost = facts.value(u"cost"_s).toDouble();
    shaped.insert(u"cost"_s, cost > 0 ? ChatWords::cost(cost) : QString {});
    const auto credits = facts.value(u"credits"_s).toObject();
    if (!credits.isEmpty()) {
        const auto spent = credits.value(u"used"_s).toDouble();
        QVariantMap shown { { u"spent"_s, ChatWords::credits(spent) } };
        const auto limit = credits.value(u"limit"_s);
        if (limit.isDouble()) {
            shown.insert({ { u"limit"_s, ChatWords::credits(limit.toDouble()) },
                { u"used"_s, credits.value(u"share"_s).toInt() },
                { u"level"_s, credits.value(u"level"_s).toString() } });
        }
        shaped.insert(u"credits"_s, shown);
    }
    return shaped;
}

// Temporary indices and collections for one full projection of the thread.
struct SessionChat::Layout {
    QVariantList lines;
    QVariantList album;
    QSet<QString> inAlbum;
    QSet<QString> kept;
    QSet<QString> expandable;
    QHash<QString, Written> written;

    void addToAlbum(const QVariantList& pictures) { appendPictures(album, inAlbum, pictures); }
    void work(SessionChat& session, const Row& row, QVariantMap& line);
};

void SessionChat::Layout::work(SessionChat& session, const Row& row, QVariantMap& line)
{
    expandable.insert(row.id);
    expandable.insert(row.id + u".rail"_s);
    expandable.insert(row.id + u".thought"_s);
    expandable.insert(row.id + u".files"_s);
    const auto stepCount = row.trail.value(u"steps"_s).toInt();
    const auto decisionsCount = row.trail.value(u"decisions"_s).toInt();
    const auto helpersCount = row.trail.value(u"helpers"_s).toInt();
    const auto failedCount = row.trail.value(u"failed"_s).toInt();
    const auto asking = row.trail.value(u"asking"_s).toBool();
    const auto duration = row.trail.value(u"ms"_s).toInteger();
    const auto batches = row.trail.value(u"batches"_s).toArray();
    QStringList reasoningTexts;
    QVariantList pictures;
    QSet<QString> seenPictures;
    QStringList pictureFiles;
    FileChanges changes;
    FileChanges group;
    QString firstFailed;
    QString firstHelper;
    QVariantList railEntries;
    const auto flushFileBatch = [&] {
        if (group.files.isEmpty())
            return;
        const auto id = u"files."_s + group.first;
        expandable.insert(id);
        railEntries.append(QVariantMap {
            { u"id"_s, id }, { u"kind"_s, u"fileBatch"_s },
            { u"count"_s, group.files.size() },
            { u"added"_s, group.added }, { u"removed"_s, group.removed },
            { u"files"_s, group.files },
        });
        group = {};
    };

    qsizetype batch = 0;
    for (qsizetype index = 0; index < row.work.size(); ++index) {
        const auto& item = row.work.at(index);
        if (batch < batches.size() && index == batches.at(batch).toObject().value(u"end"_s).toInt()) {
            flushFileBatch();
            ++batch;
        }
        const bool batched = batch < batches.size() && index >= batches.at(batch).toObject().value(u"start"_s).toInt();
        const auto itemKind = kindOf(item);
        const auto id = text(item, "id");
        if (itemKind == "reasoning"_L1) {
            const auto thought = text(body(item), "text");
            if (!thought.isEmpty())
                reasoningTexts.append(thought);
            continue;
        }
        if (itemKind != "tool"_L1)
            continue;
        const auto tool = toolOf(item);
        const auto shape = detailKind(tool);
        if (shape == "plan"_L1)
            kept.insert(id + u".plan"_s);
        if (shape == "agent"_L1)
            kept.insert(id + u".said"_s);
        const auto shown = session.step(item);
        if (firstFailed.isEmpty() && shown.value(u"indicator"_s).toString() == "failed"_L1)
            firstFailed = id;
        if (text(tool, "kind") == "agent"_L1 && firstHelper.isEmpty())
            firstHelper = id;
        if (shown.value(u"opens"_s).toBool())
            expandable.insert(id);
        const auto images = shown.value(u"pictures"_s).toList();
        appendPictures(pictures, seenPictures, images);
        const auto reference = shown.value(u"pictureReference"_s).toString();
        if (!reference.isEmpty())
            pictureFiles.append(reference);

        if (text(tool, "state") == "done"_L1 && shape == "change"_L1) {
            const auto files = shown.value(u"detail"_s).toMap().value(u"files"_s).toList();
            changes.add(id, files);
            if (batched)
                group.add(id, files);
        }
        if (!batched) {
            if (activeTool(tool) && shape == "command"_L1)
                written.insert(id, Written { .line = lines.size(), .entry = railEntries.size() });
            railEntries.append(shown);
        }
    }
    flushFileBatch();

    addToAlbum(pictures);
    pictureFiles.removeDuplicates();
    QString summary;
    if (asking) {
        summary = QCoreApplication::translate("ChatStep", "Needs your answer");
    } else {
        summary = ChatWords::trail(stepCount, decisionsCount);
    }
    line.insert({
        { u"summary"_s, summary },
        { u"stepsCount"_s, stepCount },
        { u"failedCount"_s, failedCount },
        { u"helpersCount"_s, helpersCount },
        { u"duration"_s, duration >= 1000 ? ChatWords::duration(duration) : QString {} },
        { u"reasoning"_s, reasoningTexts },
        { u"pictures"_s, pictures },
        { u"pictureFiles"_s, pictureFiles.join(u" · "_s) },
        { u"changedFiles"_s, changes.files },
        { u"changedAdded"_s, changes.added },
        { u"changedRemoved"_s, changes.removed },
        { u"firstFailed"_s, firstFailed },
        { u"firstHelper"_s, firstHelper },
        { u"railEntries"_s, railEntries },
    });
    if (asking || failedCount)
        line.insert(u"indicator"_s, asking ? u"question"_s : u"failed"_s);
}

void SessionChat::shape()
{
    if (m_destination != m_chat->destination) {
        m_destination = m_chat->destination;
        m_reading.clear();
        m_thread.closeAllBut({});
        emit conversationChanged();
    }
    m_needsShape = m_visible == 0;
    if (m_needsShape)
        return;
    QVariantList peers;
    for (const auto& value : m_chat->peers) {
        const auto peer = value.toObject();
        peers.append(QVariantMap { { u"terminal"_s, text(peer, "terminal") }, { u"name"_s, text(peer, "name") },
            { u"agent"_s, text(peer, "agent") }, { u"place"_s, text(peer, "place") } });
    }
    if (peers != m_peers) {
        m_peers = peers;
        emit peersChanged();
    }
    auto folded = rows(m_chat->items, m_chat->rows);
    for (const auto& value : m_chat->queued) {
        const auto waiting = value.toObject();
        if (!waiting.value(u"starting"_s).toBool())
            continue;
        auto& row = folded.emplaceBack();
        row.id = text(waiting, "id");
        row.kind = u"person"_s;
        row.item = { { u"body"_s, waiting } };
        break;
    }
    Layout out;
    std::optional<QDate> day;
    bool agentBefore = false;
    for (const auto& row : std::as_const(folded)) {
        if (row.at > 0) {
            const auto date = QDateTime::fromMSecsSinceEpoch(row.at).date();
            if (day && *day != date) {
                out.lines.append(QVariantMap { { u"id"_s, u"day."_s + row.id },
                    { u"kind"_s, u"day"_s }, { u"at"_s, row.at } });
                agentBefore = false;
            }
            day = date;
        }
        const bool agents = row.agents();
        QVariantMap line { { u"id"_s, row.id }, { u"kind"_s, row.kind },
            { u"at"_s, row.at }, { u"agents"_s, agents }, { u"lead"_s, agents && !agentBefore } };
        agentBefore = agents;
        if (row.kind == "person"_L1) {
            const auto values = body(row.item);
            const auto by = values.value(u"by"_s).toObject();
            const auto pictures = shownPictures(values.value(u"pictures"_s), row.id);
            line.insert({ { u"text"_s, text(values, "text") }, { u"byId"_s, text(by, "id") },
                { u"byName"_s, text(by, "name") }, { u"pictures"_s, pictures },
                { u"files"_s, fileNames(values) } });
            if (const auto relay = values.value(u"relay"_s).toObject(); !relay.isEmpty()) {
                auto shown = relay.toVariantMap();
                shown.insert(u"sessionId"_s,
                    peerSession(m_chat->peers, text(relay, "session"), relay.value(u"sessionId"_s)));
                line.insert(u"relay"_s, shown);
            }
            insertMentions(line, values, m_chat->peers);
            out.addToAlbum(pictures);
        } else if (row.kind == "pictures"_L1) {
            const auto values = body(row.item);
            const auto pictures = shownPictures(values.value(u"pictures"_s), row.id, text(values, "text"));
            line.insert({ { u"text"_s, text(values, "text") }, { u"pictures"_s, pictures } });
            out.addToAlbum(pictures);
        } else if (row.kind == "reasoning"_L1) {
            out.expandable.insert(row.id);
            line.insert({ { u"text"_s, text(body(row.item), "text") }, { u"live"_s, row.live } });
            if (row.live)
                out.written.insert(row.id, Written { .line = out.lines.size() });
        } else if (row.kind == "canvasFile"_L1) {
            line.insert(body(row.item).toVariantMap());
        } else if (row.kind == "sources"_L1) {
            out.expandable.insert(row.id);
            line.insert(body(row.item).toVariantMap());
        } else if (row.kind == "answer"_L1 || row.kind == "plan"_L1) {
            out.kept.insert(row.id);
            showProse(row.id, row.text);
            if (row.live)
                out.written.insert(row.id, Written { .line = out.lines.size(), .prose = true });
            line.insert({ { u"live"_s, row.live }, { u"text"_s, row.text },
                { u"ends"_s, !row.close.isEmpty() } });
            if (!row.close.isEmpty())
                insertClose(line, row.close);
        } else if (row.kind == "work"_L1) {
            out.work(*this, row, line);
        } else if (row.kind == "end"_L1 && !row.close.isEmpty()) {
            if (!row.text.isEmpty())
                line.insert(u"text"_s, row.text);
            insertClose(line, row.close);
        } else if (row.kind == "note"_L1) {
            const auto note = body(row.item).value(u"note"_s).toObject();
            line.insert({ { u"note"_s, row.text }, { u"error"_s, text(note, "error") },
                { u"text"_s, text(note, "text") } });
        }
        out.lines.append(line);
    }
    m_thread.closeAllBut(out.expandable);
    if (!m_chat->now.isEmpty())
        out.lines.append(QVariantMap { { u"id"_s, u"now"_s }, { u"kind"_s, u"now"_s },
            { u"agents"_s, true }, { u"lead"_s, !agentBefore }, { u"at"_s, 0 },
            { u"words"_s, nowWords() } });
    for (auto index = out.lines.size() - 1; index >= 0; --index) {
        auto line = out.lines.at(index).toMap();
        const auto kind = line.value(u"kind"_s).toString();
        const bool isFooter = (kind == "end"_L1 && !line.value(u"text"_s).toString().isEmpty())
            || ((kind == "answer"_L1 || kind == "plan"_L1) && line.value(u"ends"_s).toBool());
        if (isFooter) {
            line.insert(u"latest"_s, true);
            out.lines[index] = line;
            break;
        }
    }
    m_written = std::move(out.written);
    m_thread.setValues(out.lines);
    const bool empty = folded.isEmpty() && !working();
    if (empty != m_empty) {
        m_empty = empty;
        emit threadChanged();
    }
    if (!m_ask.isEmpty())
        out.kept.insert(m_ask.value(u"id"_s).toString() + u".ask"_s);
    QVariantList queued;
    for (const auto& value : m_chat->queued) {
        const auto waiting = value.toObject();
        if (waiting.value(u"starting"_s).toBool())
            continue;
        const auto pictures = shownPictures(waiting.value(u"pictures"_s), u"queued."_s + text(waiting, "id"));
        QVariantMap entry { { u"id"_s, text(waiting, "id") }, { u"text"_s, text(waiting, "text") },
            { u"refused"_s, text(waiting, "refused") },
            { u"terminal"_s, waiting.value(u"terminal"_s).toBool() },
            { u"given"_s, text(waiting, "given") }, { u"pictures"_s, pictures },
            { u"files"_s, fileNames(waiting) } };
        insertMentions(entry, waiting, m_chat->peers);
        queued.append(entry);
        out.addToAlbum(pictures);
    }
    if (queued != m_queued) {
        m_queued = queued;
        emit queuedChanged();
    }
    if (out.album != m_album) {
        m_album = out.album;
        emit albumChanged();
    }
    QVariantList helpers;
    for (const auto& value : std::as_const(m_chat->helpers)) {
        const auto detail = value.toObject();
        const auto key = text(detail, "id") + u".said"_s;
        out.kept.insert(key);
        const auto summary = said(key, text(detail, "said"));
        QVariantMap helper { { u"id"_s, text(detail, "id") }, { u"name"_s, text(detail, "name") },
            { u"task"_s, text(detail, "task") }, { u"steps"_s, detail.value(u"steps"_s).toInt() },
            { u"said"_s, summary.rich }, { u"saidWords"_s, summary.plain } };
        const auto doing = detail.value(u"doing"_s).toObject();
        if (!doing.isEmpty())
            helper.insert(u"doing"_s, QVariantMap { { u"kind"_s, text(doing, "kind") },
                { u"target"_s, text(doing, "target") }, { u"icon"_s, ChatWords::icon(text(doing, "kind")) } });
        helpers.append(helper);
    }
    m_thread.retain(out.kept);
    m_summaries.removeIf([&out](const auto& entry) { return !out.kept.contains(entry.key()); });
    if (helpers != m_helpers) {
        m_helpers = helpers;
        emit helpersChanged();
    }
    showControls();
}

void SessionChat::showControls()
{
    const bool unfinished = std::ranges::any_of(m_chat->tasks, [](const QJsonValue& task) {
        return text(task.toObject(), "state") != "done"_L1;
    });
    const auto tasks = unfinished ? m_chat->tasks.toVariantList() : QVariantList {};
    if (tasks != m_tasks) {
        m_tasks = tasks;
        emit tasksChanged();
    }
    const auto facts = shapedFacts();
    if (facts != m_facts) {
        m_facts = facts;
        emit factsChanged();
    }
    QVariantList commands;
    for (const auto& value : m_chat->commands) {
        const auto command = value.toObject();
        commands.append(QVariantMap { { u"name"_s, text(command, "name") },
            { u"description"_s, text(command, "description") }, { u"opens"_s, text(command, "opens") },
            { u"terminal"_s, command.value(u"terminal"_s).toBool() },
            { u"origin"_s, text(command, "origin") }, { u"hint"_s, text(command, "hint") } });
    }
    if (commands != m_commands) {
        m_commands = commands;
        emit commandsChanged();
    }
    QVariantList settings;
    for (const auto& value : m_chat->settings) {
        const auto setting = value.toObject();
        QStringList options;
        for (const auto& option : setting.value(u"options"_s).toArray())
            options.append(option.toString());
        settings.append(QVariantMap { { u"key"_s, text(setting, "key") }, { u"label"_s, text(setting, "label") },
            { u"description"_s, text(setting, "description") }, { u"kind"_s, text(setting, "kind") },
            { u"value"_s, text(setting, "value") }, { u"options"_s, options },
            { u"locked"_s, setting.value(u"locked"_s).toBool() },
            { u"refusal"_s, text(setting, "refusal") } });
    }
    if (settings != m_settings) {
        m_settings = settings;
        emit settingsChanged();
    }
}

}
