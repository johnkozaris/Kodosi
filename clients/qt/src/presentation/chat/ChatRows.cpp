#include "presentation/chat/SessionChat.hpp"
#include "presentation/chat/ChatItem.hpp"
#include "presentation/AgentLauncherModel.hpp"
#include "presentation/chat/ChatWords.hpp"
#include "presentation/SessionCatalogModel.hpp"

#include <QDateTime>
#include <QLocale>

#include <algorithm>
#include <utility>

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
        shown.append(QVariantMap { { QStringLiteral("id"), place + u'/' + QString::number(index) },
            { QStringLiteral("name"), text(picture, "name") },
            { QStringLiteral("width"), picture.value(QStringLiteral("width")).toInt() },
            { QStringLiteral("height"), picture.value(QStringLiteral("height")).toInt() },
            { QStringLiteral("text"), words } });
    }
    return shown;
}

void appendPictures(QVariantList& list, QSet<QString>& seen, const QVariantList& pictures)
{
    for (const auto& picture : pictures) {
        const auto name = picture.toMap().value(QStringLiteral("name")).toString();
        if (name.isEmpty() || seen.contains(name))
            continue;
        seen.insert(name);
        list.append(picture);
    }
}

QStringList fileNames(const QJsonObject& message)
{
    QStringList names;
    for (const auto& file : message.value(QStringLiteral("files")).toArray())
        names.append(text(file.toObject(), "name"));
    return names;
}

qint64 at(const QJsonObject& item)
{
    return static_cast<qint64>(item.value(QStringLiteral("at")).toDouble());
}

QString indicator(const QJsonObject& tool)
{
    const auto state = text(tool, "state");
    bool failed = state == QStringLiteral("failed");
    if (state == QStringLiteral("asking"))
        return QStringLiteral("question");
    if (text(tool, "kind") == QStringLiteral("agent")) {
        for (const auto& child : tool.value(QStringLiteral("detail")).toObject().value(QStringLiteral("children")).toArray()) {
            const auto childState = text(child.toObject(), "state");
            if (childState == QStringLiteral("asking"))
                return QStringLiteral("question");
            failed |= childState == QStringLiteral("failed");
        }
    }
    return failed ? QStringLiteral("failed") : QString {};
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
        if (kind == QStringLiteral("person"))
            return false;
        if (kind == QStringLiteral("note"))
            return text != QStringLiteral("compacted") && text != QStringLiteral("reverted");
        return true;
    }
};

QList<Row> rows(const QList<QJsonObject>& items, const QJsonArray& plan)
{
    QList<Row> rows;
    rows.reserve(plan.size());
    for (const auto& value : plan) {
        const auto line = value.toObject();
        const auto index = line.value(QStringLiteral("item")).toInt(-1);
        if (index < 0 || index >= items.size())
            continue;
        const auto& item = items.at(index);
        auto& row = rows.emplaceBack();
        row.id = text(item, "id");
        row.at = at(item);
        row.kind = kindOf(item);
        row.item = item;
        row.live = line.value(QStringLiteral("live")).toBool();
        row.close = line.value(QStringLiteral("end")).toObject();
        row.trail = line.value(QStringLiteral("work")).toObject();
        if (!row.trail.isEmpty() || row.kind == QStringLiteral("sources")) {
            QList<QJsonObject> members { item };
            for (const auto& span : line.value(QStringLiteral("rest")).toArray()) {
                const auto first = span.toObject().value(QStringLiteral("start")).toInt(-1);
                const auto end = span.toObject().value(QStringLiteral("end")).toInt(-1);
                if (first > index && first < end && end <= items.size())
                    members.append(items.sliced(first, end - first));
            }
            if (!row.trail.isEmpty()) {
                row.kind = QStringLiteral("work");
                row.id.prepend(QStringLiteral("work."));
                row.work = std::move(members);
            } else {
                QJsonArray sources;
                for (const auto& member : std::as_const(members)) {
                    for (const auto& source : body(member).value(QStringLiteral("sources")).toArray())
                        sources.append(source);
                }
                auto content = body(item);
                content.insert(QStringLiteral("sources"), sources);
                row.item.insert(QStringLiteral("body"), content);
            }
        } else if (row.kind == QStringLiteral("note")) {
            row.text = text(body(item).value(QStringLiteral("note")).toObject(), "kind");
        } else if (row.kind == QStringLiteral("text") || row.kind == QStringLiteral("tool")) {
            const auto plan = row.kind == QStringLiteral("tool");
            row.text = text(plan ? toolOf(item).value(QStringLiteral("detail")).toObject() : body(item), "text");
            row.kind = plan ? QStringLiteral("plan") : QStringLiteral("answer");
        }
        if (row.close.value(QStringLiteral("separate")).toBool()) {
            if (row.kind != QStringLiteral("turn"))
                row.id.prepend(QStringLiteral("foot."));
            row.kind = QStringLiteral("end");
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
            const auto path = file.value(QStringLiteral("path")).toString();
            const auto plus = file.value(QStringLiteral("added")).toLongLong();
            const auto minus = file.value(QStringLiteral("removed")).toLongLong();
            added += plus;
            removed += minus;
            const auto found = offsets.constFind(path);
            if (found == offsets.cend()) {
                const auto display = file.take(QStringLiteral("display")).toString();
                const auto trimmed = QStringView(display).sliced(display.startsWith(u'/') ? 1 : 0);
                file.insert(QStringLiteral("id"), entries.size() == 1 ? step : step + u'.' + QString::number(i));
                file.insert(QStringLiteral("path"), display);
                file.insert(QStringLiteral("topDir"), trimmed.first(trimmed.indexOf(u'/') + 1).toString());
                offsets.insert(path, files.size());
                files.append(file);
                continue;
            }
            auto merged = files.at(*found).toMap();
            auto lines = merged.value(QStringLiteral("lines")).toList();
            const auto more = file.value(QStringLiteral("lines")).toList();
            const auto room = mostChangeLines - lines.size();
            lines.append(more.first(std::min(room, more.size())));
            merged.insert(QStringLiteral("lines"), lines);
            if (more.size() > room || file.value(QStringLiteral("more")).toBool())
                merged.insert(QStringLiteral("more"), true);
            merged.insert(QStringLiteral("added"), merged.value(QStringLiteral("added")).toLongLong() + plus);
            merged.insert(QStringLiteral("removed"), merged.value(QStringLiteral("removed")).toLongLong() + minus);
            files[*found] = merged;
        }
    }
};

bool mono(const QString& kind)
{
    static const QSet<QString> code { QStringLiteral("command"), QStringLiteral("read"), QStringLiteral("edit"),
        QStringLiteral("write"), QStringLiteral("search") };
    return code.contains(kind);
}

QVariantList changeLines(const QJsonArray& lines, qsizetype most)
{
    QVariantList shaped;
    for (qsizetype index = 0; index < std::min(lines.size(), most); ++index) {
        const auto line = lines.at(index).toObject();
        shaped.append(QVariantMap { { QStringLiteral("sign"), text(line, "sign") }, { QStringLiteral("text"), text(line, "text") } });
    }
    return shaped;
}

std::pair<QString, bool> offer(const QJsonObject& always)
{
    const auto kind = text(always, "kind");
    if (kind == QStringLiteral("rule"))
        return { text(always, "text"), true };
    if (kind == QStringLiteral("mode"))
        return { ChatWords::mode(text(always, "mode")), false };
    return {};
}

QString planLabel(const QString& choice)
{
    if (choice == QStringLiteral("go"))
        return SessionChat::tr("Approve");
    if (choice == QStringLiteral("ask"))
        return SessionChat::tr("Approve, and ask before each change");
    if (choice == QStringLiteral("edits"))
        return SessionChat::tr("Approve, and allow its edits");
    if (choice == QStringLiteral("auto"))
        return SessionChat::tr("Approve, and use the safety check");
    if (choice == QStringLiteral("alone"))
        return SessionChat::tr("Approve, and ask nothing");
    if (choice == QStringLiteral("helpers"))
        return SessionChat::tr("Approve, and let helpers work alone");
    if (choice == QStringLiteral("leave"))
        return SessionChat::tr("Leave plan mode");
    return {};
}

void insertClose(QVariantMap& line, const QJsonObject& close)
{
    const auto ms = close.value(QStringLiteral("ms")).toInteger();
    line.insert({ { QStringLiteral("end"), text(close, "how") },
        { QStringLiteral("worked"), ms > 0 ? SessionChat::tr("worked for %1").arg(ChatWords::duration(ms)) : QString {} } });
}

void insertMentions(QVariantMap& shown, const QJsonObject& said)
{
    shown.insert(QStringLiteral("mentions"), said.value(QStringLiteral("mentions")).toArray().toVariantList());
    if (said.value(QStringLiteral("handoff")).isObject())
        shown.insert(QStringLiteral("handoff"), said.value(QStringLiteral("handoff")).toObject().toVariantMap());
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
            auto entries = line.value(QStringLiteral("railEntries")).toList();
            entries[written.entry] = step(*item);
            line.insert(QStringLiteral("railEntries"), entries);
        } else {
            const auto values = kindOf(*item) == QStringLiteral("tool") ? toolOf(*item).value(QStringLiteral("detail")).toObject() : body(*item);
            const auto words = text(values, "text");
            line.insert(QStringLiteral("text"), words);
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
    if (kind == QStringLiteral("writing"))
        return tr("writing");
    if (kind == QStringLiteral("waiting"))
        return tr("waiting");
    if (kind == QStringLiteral("retrying"))
        return tr("retrying");
    if (kind == QStringLiteral("compacting"))
        return tr("compacting");
    if (kind == QStringLiteral("tool")) {
        const auto id = text(m_chat->now, "item");
        for (auto index = m_chat->items.size() - 1; index >= 0; --index) {
            const auto& item = m_chat->items.at(index);
            if (text(item, "id") == id && kindOf(item) == QStringLiteral("tool"))
                return ChatWords::step(toolOf(item));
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
    const auto detail = tool.value(QStringLiteral("detail")).toObject();
    const auto shape = detailKind(tool);
    QVariantMap shown { { QStringLiteral("kind"), shape } };
    bool opens = false;
    if (shape == QStringLiteral("command")) {
        const auto command = text(detail, "command");
        const auto output = text(detail, "output");
        const auto background = detail.value(QStringLiteral("background")).toBool();
        shown.insert({ { QStringLiteral("command"), command }, { QStringLiteral("output"), output },
            { QStringLiteral("background"), background },
            { QStringLiteral("code"), command != target || !output.isEmpty() } });
        opens = !output.isEmpty() || background || command != target;
    } else if (shape == QStringLiteral("change")) {
        QVariantList shapedFiles;
        for (const auto& fileVal : detail.value(QStringLiteral("files")).toArray()) {
            const auto fileObj = fileVal.toObject();
            const auto filePath = text(fileObj, "path");
            const auto fileLines = fileObj.value(QStringLiteral("lines")).toArray();
            shapedFiles.append(QVariantMap {
                { QStringLiteral("path"), filePath },
                { QStringLiteral("display"), fileObj.value(QStringLiteral("display")).toString(filePath) },
                { QStringLiteral("name"), SessionCatalogModel::folderName(filePath) },
                { QStringLiteral("added"), fileObj.value(QStringLiteral("added")).toInt() },
                { QStringLiteral("removed"), fileObj.value(QStringLiteral("removed")).toInt() },
                { QStringLiteral("lines"), changeLines(fileLines, mostChangeLines) },
                { QStringLiteral("more"), fileLines.size() > mostChangeLines },
            });
        }
        shown.insert(QStringLiteral("files"), shapedFiles);
        opens = true;
    } else if (shape == QStringLiteral("output")) {
        shown.insert(QStringLiteral("text"), text(detail, "text"));
        opens = !text(detail, "text").isEmpty();
    } else if (shape == QStringLiteral("mcp")) {
        shown = detail.toVariantMap();
        if (detail.value(QStringLiteral("ms")).isDouble()) {
            const auto ms = static_cast<qint64>(detail.value(QStringLiteral("ms")).toDouble());
            shown.insert(QStringLiteral("duration"), ms >= 1000 ? ChatWords::duration(ms) : QStringLiteral("%1 ms").arg(ms));
        }
        opens = true;
    } else if (shape == QStringLiteral("question")) {
        const auto questions = detail.value(QStringLiteral("questions")).toArray();
        const auto given = detail.value(QStringLiteral("answers")).toArray();
        QVariantList pairs;
        for (qsizetype index = 0; index < questions.size(); ++index)
            pairs.append(QVariantMap { { QStringLiteral("question"), text(questions.at(index).toObject(), "question") },
                { QStringLiteral("answer"), index < given.size() ? given.at(index).toString() : QString {} } });
        shown.insert(QStringLiteral("pairs"), pairs);
        opens = !questions.isEmpty();
    } else if (shape == QStringLiteral("plan")) {
        shown.insert(QStringLiteral("blocks"), showProse(id + QStringLiteral(".plan"), text(detail, "text"))->values());
        opens = true;
    } else if (shape == QStringLiteral("agent")) {
        const auto doing = detail.value(QStringLiteral("doing")).toObject();
        shown.insert({ { QStringLiteral("name"), text(detail, "name") },
            { QStringLiteral("steps"), detail.value(QStringLiteral("steps")).toInt() },
            { QStringLiteral("doing"), doing.isEmpty() ? QString {} : text(doing, "target") },
            { QStringLiteral("doingIcon"), doing.isEmpty() ? QString {} : ChatWords::icon(text(doing, "kind")) },
            { QStringLiteral("said"), said(id + QStringLiteral(".said"), text(detail, "said")).rich },
            { QStringLiteral("children"), detail.value(QStringLiteral("children")).toArray().toVariantList() } });
        opens = true;
    }
    const auto pictureTarget = text(tool, "pictureTarget");
    auto pictures = shownPictures(tool.value(QStringLiteral("pictures")), id, pictureTarget);
    QString reference;
    if (!pictureTarget.isEmpty() && text(tool, "state") == QStringLiteral("done")
        && std::ranges::all_of(pictures, [](const QVariant& picture) {
               return picture.toMap().value(QStringLiteral("name")).toString().isEmpty();
           })) {
        pictures.clear();
        auto caption = tool;
        caption.insert(QStringLiteral("target"), pictureTarget);
        reference = ChatWords::step(caption);
    }
    QVariantMap entry { { QStringLiteral("kind"), QStringLiteral("step") },
        { QStringLiteral("id"), id }, { QStringLiteral("tool"), kind },
        { QStringLiteral("icon"), ChatWords::icon(kind) }, { QStringLiteral("words"), ChatWords::step(tool) },
        { QStringLiteral("mono"), mono(kind) }, { QStringLiteral("open"), activeTool(tool) },
        { QStringLiteral("state"), text(tool, "state") }, { QStringLiteral("name"), text(tool, "name") },
        { QStringLiteral("target"), target }, { QStringLiteral("opens"), opens || !pictures.isEmpty() },
        { QStringLiteral("detail"), shown }, { QStringLiteral("pictures"), pictures },
        { QStringLiteral("pictureReference"), reference } };
    const auto ind = indicator(tool);
    if (!ind.isEmpty())
        entry.insert(QStringLiteral("indicator"), ind);
    return entry;
}

QVariantMap SessionChat::shapedAsk(const QJsonObject& ask)
{
    const auto values = ask.value(QStringLiteral("body")).toObject();
    const auto kind = text(values, "kind");
    QVariantMap shaped { { QStringLiteral("id"), text(ask, "id") }, { QStringLiteral("kind"), kind },
        { QStringLiteral("version"), m_askVersion } };
    if (kind == QStringLiteral("permission")) {
        const auto tool = values.value(QStringLiteral("tool")).toObject();
        const auto target = text(tool, "target");
        const auto detail = tool.value(QStringLiteral("detail")).toObject();
        const auto command = detailKind(tool) == QStringLiteral("command") ? text(detail, "command") : QString {};
        const auto permission = values.value(QStringLiteral("always")).toObject();
        const auto [always, code] = offer(permission);
        QVariantList lines;
        for (const auto& file : detail.value(QStringLiteral("files")).toArray()) {
            lines.append(changeLines(file.toObject().value(QStringLiteral("lines")).toArray(), mostAskLines - lines.size()));
            if (lines.size() == mostAskLines)
                break;
        }
        shaped.insert({ { QStringLiteral("icon"), ChatWords::icon(text(tool, "kind")) },
            { QStringLiteral("name"), text(tool, "name") },
            { QStringLiteral("title"), target.isEmpty() ? text(tool, "name") : target },
            { QStringLiteral("command"), command },
            { QStringLiteral("lines"), lines },
            { QStringLiteral("always"), always }, { QStringLiteral("alwaysCode"), code },
            { QStringLiteral("sessionOnly"), permission.value(QStringLiteral("session")).toBool() },
            { QStringLiteral("helper"), text(values, "helper") } });
    } else if (kind == QStringLiteral("question")) {
        const auto questions = values.value(QStringLiteral("questions")).toArray();
        QVariantList shapedQuestions;
        QStringList topics;
        for (const auto& value : questions) {
            const auto question = value.toObject();
            if (!text(question, "header").isEmpty())
                topics.append(text(question, "header"));
            QVariantList options;
            for (const auto& option : question.value(QStringLiteral("options")).toArray())
                options.append(QVariantMap { { QStringLiteral("label"), text(option.toObject(), "label") },
                    { QStringLiteral("description"), text(option.toObject(), "description") } });
            shapedQuestions.append(QVariantMap { { QStringLiteral("question"), text(question, "question") },
                { QStringLiteral("multiple"), question.value(QStringLiteral("multiple")).toBool() },
                { QStringLiteral("optional"), question.value(QStringLiteral("optional")).toBool() },
                { QStringLiteral("options"), options } });
        }
        shaped.insert({ { QStringLiteral("questions"), shapedQuestions },
            { QStringLiteral("topics"), topics.join(QStringLiteral(" · ")) },
            { QStringLiteral("direct"), questions.size() == 1
                    && !questions.first().toObject().value(QStringLiteral("optional")).toBool()
                    && !questions.first().toObject().value(QStringLiteral("multiple")).toBool() } });
    } else if (kind == QStringLiteral("plan")) {
        QVariantList choices;
        for (const auto& choice : values.value(QStringLiteral("choices")).toArray())
            choices.append(QVariantMap { { QStringLiteral("choice"), choice.toString() },
                { QStringLiteral("label"), planLabel(choice.toString()) } });
        shaped.insert({ { QStringLiteral("blocks"), showProse(text(ask, "id") + QStringLiteral(".ask"), text(values, "text"))->values() },
            { QStringLiteral("choices"), choices } });
    }
    return shaped;
}

QVariantMap SessionChat::shapedFacts() const
{
    const auto& facts = m_chat->facts;
    QVariantMap shaped { { QStringLiteral("agent"), text(facts, "agent") }, { QStringLiteral("model"), text(facts, "model") },
        { QStringLiteral("effort"), text(facts, "effort") },
        { QStringLiteral("background"), facts.value(QStringLiteral("background")).toInt() } };
    const auto mode = text(facts, "mode");
    shaped.insert({ { QStringLiteral("mode"), mode }, { QStringLiteral("modeLabel"), ChatWords::mode(mode) },
        { QStringLiteral("modeIcon"), ChatWords::modeIcon(mode) } });
    const auto context = facts.value(QStringLiteral("context")).toObject();
    if (!context.isEmpty()) {
        shaped.insert({ { QStringLiteral("context"), context.value(QStringLiteral("used")).toInt() },
            { QStringLiteral("contextLevel"), context.value(QStringLiteral("level")).toString() } });
        const QLocale locale;
        shaped.insert(QStringLiteral("tokens"), tr("%1 of %2 tokens")
                .arg(locale.toString(static_cast<qint64>(context.value(QStringLiteral("tokens")).toDouble())),
                    locale.toString(static_cast<qint64>(context.value(QStringLiteral("window")).toDouble()))));
    }
    QVariantList limits;
    for (const auto& limit : facts.value(QStringLiteral("limits")).toArray())
        limits.append(AgentLauncherModel::describedLimit(limit.toObject().toVariantMap()));
    shaped.insert(QStringLiteral("limits"), limits);
    shaped.insert(QStringLiteral("limit"), AgentLauncherModel::nearestLimit(limits, {}));
    const auto cost = facts.value(QStringLiteral("cost")).toDouble();
    shaped.insert(QStringLiteral("cost"), cost > 0 ? ChatWords::cost(cost) : QString {});
    const auto credits = facts.value(QStringLiteral("credits")).toObject();
    if (!credits.isEmpty()) {
        const auto spent = credits.value(QStringLiteral("used")).toDouble();
        QVariantMap shown { { QStringLiteral("spent"), ChatWords::credits(spent) } };
        const auto limit = credits.value(QStringLiteral("limit"));
        if (limit.isDouble()) {
            shown.insert({ { QStringLiteral("limit"), ChatWords::credits(limit.toDouble()) },
                { QStringLiteral("used"), credits.value(QStringLiteral("share")).toInt() },
                { QStringLiteral("level"), credits.value(QStringLiteral("level")).toString() } });
        }
        shaped.insert(QStringLiteral("credits"), shown);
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
    expandable.insert(row.id + QStringLiteral(".rail"));
    expandable.insert(row.id + QStringLiteral(".thought"));
    expandable.insert(row.id + QStringLiteral(".files"));
    const auto stepCount = row.trail.value(QStringLiteral("steps")).toInt();
    const auto decisionsCount = row.trail.value(QStringLiteral("decisions")).toInt();
    const auto helpersCount = row.trail.value(QStringLiteral("helpers")).toInt();
    const auto failedCount = row.trail.value(QStringLiteral("failed")).toInt();
    const auto asking = row.trail.value(QStringLiteral("asking")).toBool();
    const auto duration = row.trail.value(QStringLiteral("ms")).toInteger();
    const auto batches = row.trail.value(QStringLiteral("batches")).toArray();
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
        const auto id = QStringLiteral("files.") + group.first;
        expandable.insert(id);
        railEntries.append(QVariantMap {
            { QStringLiteral("id"), id }, { QStringLiteral("kind"), QStringLiteral("fileBatch") },
            { QStringLiteral("count"), group.files.size() },
            { QStringLiteral("added"), group.added }, { QStringLiteral("removed"), group.removed },
            { QStringLiteral("files"), group.files },
        });
        group = {};
    };

    qsizetype batch = 0;
    for (qsizetype index = 0; index < row.work.size(); ++index) {
        const auto& item = row.work.at(index);
        if (batch < batches.size() && index == batches.at(batch).toObject().value(QStringLiteral("end")).toInt()) {
            flushFileBatch();
            ++batch;
        }
        const bool batched = batch < batches.size() && index >= batches.at(batch).toObject().value(QStringLiteral("start")).toInt();
        const auto itemKind = kindOf(item);
        const auto id = text(item, "id");
        if (itemKind == QStringLiteral("reasoning")) {
            const auto thought = text(body(item), "text");
            if (!thought.isEmpty())
                reasoningTexts.append(thought);
            continue;
        }
        if (itemKind != QStringLiteral("tool"))
            continue;
        const auto tool = toolOf(item);
        const auto shape = detailKind(tool);
        if (shape == QStringLiteral("plan"))
            kept.insert(id + QStringLiteral(".plan"));
        if (shape == QStringLiteral("agent"))
            kept.insert(id + QStringLiteral(".said"));
        const auto shown = session.step(item);
        if (firstFailed.isEmpty() && shown.value(QStringLiteral("indicator")).toString() == QStringLiteral("failed"))
            firstFailed = id;
        if (text(tool, "kind") == QStringLiteral("agent") && firstHelper.isEmpty())
            firstHelper = id;
        if (shown.value(QStringLiteral("opens")).toBool())
            expandable.insert(id);
        const auto images = shown.value(QStringLiteral("pictures")).toList();
        appendPictures(pictures, seenPictures, images);
        const auto reference = shown.value(QStringLiteral("pictureReference")).toString();
        if (!reference.isEmpty())
            pictureFiles.append(reference);

        if (text(tool, "state") == QStringLiteral("done") && shape == QStringLiteral("change")) {
            const auto files = shown.value(QStringLiteral("detail")).toMap().value(QStringLiteral("files")).toList();
            changes.add(id, files);
            if (batched)
                group.add(id, files);
        }
        if (!batched) {
            if (activeTool(tool) && shape == QStringLiteral("command"))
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
    } else if (stepCount == 0) {
        summary = SessionChat::tr("Thought");
    } else {
        const auto stepsText = SessionChat::tr("%n steps", "", stepCount);
        summary = decisionsCount > 0 ? SessionChat::tr("%1, %2").arg(stepsText, SessionChat::tr("%n decisions", "", decisionsCount)) : stepsText;
    }
    line.insert({
        { QStringLiteral("summary"), summary },
        { QStringLiteral("stepsCount"), stepCount },
        { QStringLiteral("failedCount"), failedCount },
        { QStringLiteral("helpersCount"), helpersCount },
        { QStringLiteral("duration"), duration >= 1000 ? ChatWords::duration(duration) : QString {} },
        { QStringLiteral("reasoning"), reasoningTexts },
        { QStringLiteral("pictures"), pictures },
        { QStringLiteral("pictureFiles"), pictureFiles.join(QStringLiteral(" · ")) },
        { QStringLiteral("changedFiles"), changes.files },
        { QStringLiteral("changedAdded"), changes.added },
        { QStringLiteral("changedRemoved"), changes.removed },
        { QStringLiteral("firstFailed"), firstFailed },
        { QStringLiteral("firstHelper"), firstHelper },
        { QStringLiteral("railEntries"), railEntries },
    });
    if (asking || failedCount)
        line.insert(QStringLiteral("indicator"), asking ? QStringLiteral("question") : QStringLiteral("failed"));
}

void SessionChat::shape()
{
    if (m_destination != m_chat->destination) {
        m_destination = m_chat->destination;
        m_reading.clear();
        if (!m_opened.isEmpty()) {
            m_opened.clear();
            emit openedChanged();
        }
        emit conversationChanged();
    }
    m_needsShape = m_visible == 0;
    if (m_needsShape)
        return;
    QVariantList peers;
    for (const auto& value : m_chat->peers) {
        const auto peer = value.toObject();
        peers.append(QVariantMap { { QStringLiteral("terminal"), text(peer, "terminal") }, { QStringLiteral("name"), text(peer, "name") },
            { QStringLiteral("agent"), text(peer, "agent") }, { QStringLiteral("place"), text(peer, "place") } });
    }
    if (peers != m_peers) {
        m_peers = peers;
        emit peersChanged();
    }
    auto folded = rows(m_chat->items, m_chat->rows);
    for (const auto& value : m_chat->queued) {
        const auto waiting = value.toObject();
        if (!waiting.value(QStringLiteral("starting")).toBool())
            continue;
        auto& row = folded.emplaceBack();
        row.id = text(waiting, "id");
        row.kind = QStringLiteral("person");
        row.item = { { QStringLiteral("body"), waiting } };
        break;
    }
    Layout out;
    std::optional<QDate> day;
    bool agentBefore = false;
    for (const auto& row : std::as_const(folded)) {
        if (row.at > 0) {
            const auto date = QDateTime::fromMSecsSinceEpoch(row.at).date();
            if (day && *day != date) {
                out.lines.append(QVariantMap { { QStringLiteral("id"), QStringLiteral("day.") + row.id },
                    { QStringLiteral("kind"), QStringLiteral("day") }, { QStringLiteral("at"), row.at } });
                agentBefore = false;
            }
            day = date;
        }
        const bool agents = row.agents();
        QVariantMap line { { QStringLiteral("id"), row.id }, { QStringLiteral("kind"), row.kind },
            { QStringLiteral("at"), row.at }, { QStringLiteral("agents"), agents }, { QStringLiteral("lead"), agents && !agentBefore } };
        agentBefore = agents;
        if (row.kind == QStringLiteral("person")) {
            const auto values = body(row.item);
            const auto by = values.value(QStringLiteral("by")).toObject();
            const auto pictures = shownPictures(values.value(QStringLiteral("pictures")), row.id);
            line.insert({ { QStringLiteral("text"), text(values, "text") }, { QStringLiteral("byId"), text(by, "id") },
                { QStringLiteral("byName"), text(by, "name") }, { QStringLiteral("pictures"), pictures },
                { QStringLiteral("files"), fileNames(values) } });
            if (const auto relay = values.value(QStringLiteral("relay")).toObject(); !relay.isEmpty()) {
                const auto session = text(relay, "session");
                QString sessionId;
                if (!session.isEmpty()) {
                    for (const auto& entry : std::as_const(m_peers)) {
                        const auto peer = entry.toMap();
                        const auto peerName = peer.value(QStringLiteral("name")).toString();
                        if (peerName == session || peerName.compare(session, Qt::CaseInsensitive) == 0) {
                            sessionId = peer.value(QStringLiteral("terminal")).toString();
                            if (peerName == session)
                                break;
                        }
                    }
                }
                line.insert(QStringLiteral("relay"),
                    QVariantMap {
                        { QStringLiteral("person"), text(relay, "person") },
                        { QStringLiteral("agent"), text(relay, "agent") },
                        { QStringLiteral("agentLabel"), text(relay, "agentLabel") },
                        { QStringLiteral("session"), session },
                        { QStringLiteral("sessionId"), sessionId },
                        { QStringLiteral("project"), text(relay, "project") },
                        { QStringLiteral("count"), relay.value(QStringLiteral("count")).toInt() },
                    });
            }
            insertMentions(line, values);
            out.addToAlbum(pictures);
        } else if (row.kind == QStringLiteral("pictures")) {
            const auto values = body(row.item);
            const auto pictures = shownPictures(values.value(QStringLiteral("pictures")), row.id, text(values, "text"));
            line.insert({ { QStringLiteral("text"), text(values, "text") }, { QStringLiteral("pictures"), pictures } });
            out.addToAlbum(pictures);
        } else if (row.kind == QStringLiteral("reasoning")) {
            out.expandable.insert(row.id);
            line.insert({ { QStringLiteral("text"), text(body(row.item), "text") }, { QStringLiteral("live"), row.live } });
            if (row.live)
                out.written.insert(row.id, Written { .line = out.lines.size() });
        } else if (row.kind == QStringLiteral("canvasFile")) {
            line.insert(body(row.item).toVariantMap());
        } else if (row.kind == QStringLiteral("sources")) {
            out.expandable.insert(row.id);
            line.insert(body(row.item).toVariantMap());
        } else if (row.kind == QStringLiteral("answer") || row.kind == QStringLiteral("plan")) {
            out.kept.insert(row.id);
            showProse(row.id, row.text);
            if (row.live)
                out.written.insert(row.id, Written { .line = out.lines.size(), .prose = true });
            line.insert({ { QStringLiteral("live"), row.live }, { QStringLiteral("text"), row.text },
                { QStringLiteral("ends"), !row.close.isEmpty() } });
            if (!row.close.isEmpty())
                insertClose(line, row.close);
        } else if (row.kind == QStringLiteral("work")) {
            out.work(*this, row, line);
        } else if (row.kind == QStringLiteral("end") && !row.close.isEmpty()) {
            if (!row.text.isEmpty())
                line.insert(QStringLiteral("text"), row.text);
            insertClose(line, row.close);
        } else if (row.kind == QStringLiteral("note")) {
            const auto note = body(row.item).value(QStringLiteral("note")).toObject();
            line.insert({ { QStringLiteral("note"), row.text }, { QStringLiteral("error"), text(note, "error") },
                { QStringLiteral("text"), text(note, "text") } });
        }
        out.lines.append(line);
    }
    if (m_opened.removeIf([&out](const QString& id) { return !out.expandable.contains(id); }))
        emit openedChanged();
    if (!m_chat->now.isEmpty())
        out.lines.append(QVariantMap { { QStringLiteral("id"), QStringLiteral("now") }, { QStringLiteral("kind"), QStringLiteral("now") },
            { QStringLiteral("agents"), true }, { QStringLiteral("lead"), !agentBefore }, { QStringLiteral("at"), 0 },
            { QStringLiteral("words"), nowWords() } });
    for (auto index = out.lines.size() - 1; index >= 0; --index) {
        auto line = out.lines.at(index).toMap();
        const auto kind = line.value(QStringLiteral("kind")).toString();
        const bool isFooter = (kind == QStringLiteral("end") && !line.value(QStringLiteral("text")).toString().isEmpty())
            || ((kind == QStringLiteral("answer") || kind == QStringLiteral("plan")) && line.value(QStringLiteral("ends")).toBool());
        if (isFooter) {
            line.insert(QStringLiteral("latest"), true);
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
        out.kept.insert(m_ask.value(QStringLiteral("id")).toString() + QStringLiteral(".ask"));
    QVariantList queued;
    for (const auto& value : m_chat->queued) {
        const auto waiting = value.toObject();
        if (waiting.value(QStringLiteral("starting")).toBool())
            continue;
        const auto pictures = shownPictures(waiting.value(QStringLiteral("pictures")), QStringLiteral("queued.") + text(waiting, "id"));
        QVariantMap entry { { QStringLiteral("id"), text(waiting, "id") }, { QStringLiteral("text"), text(waiting, "text") },
            { QStringLiteral("refused"), text(waiting, "refused") },
            { QStringLiteral("terminal"), waiting.value(QStringLiteral("terminal")).toBool() },
            { QStringLiteral("given"), text(waiting, "given") }, { QStringLiteral("pictures"), pictures },
            { QStringLiteral("files"), fileNames(waiting) } };
        insertMentions(entry, waiting);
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
        const auto key = text(detail, "id") + QStringLiteral(".said");
        out.kept.insert(key);
        const auto summary = said(key, text(detail, "said"));
        QVariantMap helper { { QStringLiteral("id"), text(detail, "id") }, { QStringLiteral("name"), text(detail, "name") },
            { QStringLiteral("task"), text(detail, "task") }, { QStringLiteral("steps"), detail.value(QStringLiteral("steps")).toInt() },
            { QStringLiteral("said"), summary.rich }, { QStringLiteral("saidWords"), summary.plain } };
        const auto doing = detail.value(QStringLiteral("doing")).toObject();
        if (!doing.isEmpty())
            helper.insert(QStringLiteral("doing"), QVariantMap { { QStringLiteral("kind"), text(doing, "kind") },
                { QStringLiteral("target"), text(doing, "target") }, { QStringLiteral("icon"), ChatWords::icon(text(doing, "kind")) } });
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
        return text(task.toObject(), "state") != QStringLiteral("done");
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
        commands.append(QVariantMap { { QStringLiteral("name"), text(command, "name") },
            { QStringLiteral("description"), text(command, "description") }, { QStringLiteral("opens"), text(command, "opens") },
            { QStringLiteral("terminal"), command.value(QStringLiteral("terminal")).toBool() },
            { QStringLiteral("origin"), text(command, "origin") }, { QStringLiteral("hint"), text(command, "hint") } });
    }
    if (commands != m_commands) {
        m_commands = commands;
        emit commandsChanged();
    }
    QVariantList settings;
    for (const auto& value : m_chat->settings) {
        const auto setting = value.toObject();
        QStringList options;
        for (const auto& option : setting.value(QStringLiteral("options")).toArray())
            options.append(option.toString());
        settings.append(QVariantMap { { QStringLiteral("key"), text(setting, "key") }, { QStringLiteral("label"), text(setting, "label") },
            { QStringLiteral("description"), text(setting, "description") }, { QStringLiteral("kind"), text(setting, "kind") },
            { QStringLiteral("value"), text(setting, "value") }, { QStringLiteral("options"), options },
            { QStringLiteral("locked"), setting.value(QStringLiteral("locked")).toBool() },
            { QStringLiteral("refusal"), text(setting, "refusal") } });
    }
    if (settings != m_settings) {
        m_settings = settings;
        emit settingsChanged();
    }
}

}
