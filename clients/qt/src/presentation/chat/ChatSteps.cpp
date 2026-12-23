#include "presentation/chat/ChatPage.hpp"
#include "presentation/chat/ChatProse.hpp"
#include "presentation/chat/ChatSnapshot.hpp"
#include "presentation/chat/ChatWords.hpp"
#include "presentation/SessionCatalogModel.hpp"

#include <algorithm>
#include <utility>

using namespace Qt::StringLiterals;

namespace kodosi {
using namespace chat;
namespace {

constexpr qsizetype mostChangeLines = 40;

bool active(const QJsonObject& tool)
{
    const auto state = text(tool, "state");
    return state == "preparing"_L1 || state == "asking"_L1 || state == "running"_L1;
}

/// A question or a failure in a step or in one of its helpers.
QString indicator(const QJsonObject& tool)
{
    QStringList states { text(tool, "state") };
    if (text(tool, "kind") == "agent"_L1) {
        for (const auto& child : detailOf(tool).value(u"children"_s).toArray())
            states.append(text(child.toObject(), "state"));
    }
    return states.contains("asking"_L1) ? u"question"_s : states.contains("failed"_L1) ? u"failed"_s : QString {};
}

QVariantList changedFiles(const QJsonArray& files)
{
    QVariantList shown;
    for (const auto& value : files) {
        const auto file = value.toObject();
        const auto path = text(file, "path");
        const auto lines = file.value(u"lines"_s).toArray();
        shown.append(QVariantMap { { u"path"_s, path }, { u"display"_s, file.value(u"display"_s).toString(path) },
            { u"name"_s, SessionCatalogModel::folderName(path) }, { u"added"_s, file.value(u"added"_s).toInt() },
            { u"removed"_s, file.value(u"removed"_s).toInt() }, { u"lines"_s, chatLines(lines, mostChangeLines) },
            { u"more"_s, lines.size() > mostChangeLines } });
    }
    return shown;
}

/// What changed in several steps, once for each file. Two files can have the same name on the screen.
struct FileChanges {
    QHash<QString, qsizetype> places;
    QVariantList files;
    QString first;
    qint64 added = 0;
    qint64 removed = 0;

    void add(const QString& step, const QVariantList& changed)
    {
        if (first.isEmpty())
            first = step;
        for (qsizetype index = 0; index < changed.size(); ++index) {
            auto file = changed.at(index).toMap();
            const auto path = file.value(u"path"_s).toString();
            const auto plus = file.value(u"added"_s).toLongLong();
            const auto minus = file.value(u"removed"_s).toLongLong();
            added += plus;
            removed += minus;
            const auto known = places.constFind(path);
            if (known == places.cend()) {
                const auto display = file.take(u"display"_s).toString();
                const auto trimmed = QStringView(display).sliced(display.startsWith(u'/') ? 1 : 0);
                file.insert({ { u"id"_s, changed.size() == 1 ? step : step + u'.' + QString::number(index) }, { u"path"_s, display },
                    { u"topDir"_s, trimmed.first(trimmed.indexOf(u'/') + 1).toString() } });
                places.insert(path, files.size());
                files.append(file);
                continue;
            }
            auto merged = files.at(*known).toMap();
            auto lines = merged.value(u"lines"_s).toList();
            const auto more = file.value(u"lines"_s).toList();
            const auto room = std::min(mostChangeLines - lines.size(), more.size());
            lines += more.first(room);
            merged.insert({ { u"lines"_s, lines },
                { u"more"_s, merged.value(u"more"_s).toBool() || file.value(u"more"_s).toBool() || more.size() > room },
                { u"added"_s, merged.value(u"added"_s).toLongLong() + plus },
                { u"removed"_s, merged.value(u"removed"_s).toLongLong() + minus } });
            files[*known] = merged;
        }
    }
};

}

QVariantList chatLines(const QJsonArray& lines, qsizetype most)
{
    QVariantList shown;
    for (qsizetype index = 0; index < std::min(lines.size(), most); ++index)
        shown.append(lines.at(index).toObject().toVariantMap());
    return shown;
}

QVariantMap chatStep(const QJsonObject& item, ChatTranscript& thread)
{
    static const QStringList code { u"command"_s, u"read"_s, u"edit"_s, u"write"_s, u"search"_s };
    const auto id = text(item, "id");
    const auto tool = toolOf(item);
    const auto kind = text(tool, "kind");
    const auto target = text(tool, "target");
    const auto detail = detailOf(tool);
    const auto shape = text(detail, "kind");
    QVariantMap shown { { u"kind"_s, shape } };
    bool opens = true;
    if (shape == "command"_L1) {
        const auto command = text(detail, "command");
        const auto output = text(detail, "output");
        const auto background = detail.value(u"background"_s).toBool();
        const bool more = command != target || !output.isEmpty();
        shown.insert({ { u"command"_s, command }, { u"output"_s, output }, { u"background"_s, background }, { u"code"_s, more } });
        opens = more || background;
    } else if (shape == "change"_L1) {
        shown.insert(u"files"_s, changedFiles(detail.value(u"files"_s).toArray()));
    } else if (shape == "output"_L1) {
        shown.insert(u"text"_s, text(detail, "text"));
        opens = !text(detail, "text").isEmpty();
    } else if (shape == "mcp"_L1) {
        shown = detail.toVariantMap();
        if (const auto ms = detail.value(u"ms"_s); ms.isDouble()) {
            const auto took = static_cast<qint64>(ms.toDouble());
            shown.insert(u"duration"_s, took >= 1000 ? ChatWords::duration(took) : u"%1 ms"_s.arg(took));
        }
    } else if (shape == "question"_L1) {
        const auto questions = detail.value(u"questions"_s).toArray();
        const auto given = detail.value(u"answers"_s).toArray();
        QVariantList pairs;
        for (const auto& question : questions)
            pairs.append(QVariantMap { { u"question"_s, text(question.toObject(), "question") }, { u"answer"_s, given.at(pairs.size()).toString() } });
        shown.insert(u"pairs"_s, pairs);
        opens = !questions.isEmpty();
    } else if (shape == "plan"_L1) {
        shown.insert(u"blocks"_s, thread.show(id + u".plan"_s, text(detail, "text"))->values());
    } else if (shape == "agent"_L1) {
        const auto doing = detail.value(u"doing"_s).toObject();
        shown.insert({ { u"name"_s, text(detail, "name") }, { u"steps"_s, detail.value(u"steps"_s).toInt() },
            { u"doing"_s, text(doing, "target") }, { u"doingIcon"_s, doing.isEmpty() ? QString {} : ChatWords::icon(text(doing, "kind")) },
            { u"said"_s, thread.said(id + u".said"_s, text(detail, "said")).rich },
            { u"children"_s, detail.value(u"children"_s).toArray().toVariantList() } });
    } else {
        opens = false;
    }
    // A picture that did not come is only named.
    const auto caption = text(tool, "caption");
    auto pictures = chatPictures(tool.value(u"pictures"_s), id, caption);
    const bool named = !caption.isEmpty() && text(tool, "state") == "done"_L1
        && std::ranges::all_of(pictures, [](const QVariant& picture) { return picture.toMap().value(u"name"_s).toString().isEmpty(); });
    if (named)
        pictures.clear();
    QVariantMap entry { { u"kind"_s, u"step"_s }, { u"id"_s, id }, { u"tool"_s, kind }, { u"icon"_s, ChatWords::icon(kind) },
        { u"words"_s, text(tool, "words") }, { u"mono"_s, code.contains(kind) }, { u"open"_s, active(tool) },
        { u"state"_s, text(tool, "state") }, { u"name"_s, text(tool, "name") }, { u"target"_s, target },
        { u"opens"_s, opens || !pictures.isEmpty() }, { u"detail"_s, shown }, { u"pictures"_s, pictures },
        { u"pictureReference"_s, named ? caption : QString {} } };
    if (const auto sign = indicator(tool); !sign.isEmpty())
        entry.insert(u"indicator"_s, sign);
    return entry;
}

void ChatPage::addTrail(QVariantMap& line, const QJsonObject& trail, const QList<QJsonObject>& items)
{
    const auto id = line.value(u"id"_s).toString();
    for (const auto part : { ""_L1, ".rail"_L1, ".thought"_L1, ".files"_L1 })
        expandable.insert(id + part);
    const auto batches = trail.value(u"batches"_s).toArray();
    QStringList thoughts;
    QStringList named;
    ChatAlbum pictures;
    FileChanges changes;
    FileChanges group;
    QString firstFailed;
    QString firstHelper;
    QVariantList entries;
    const auto closeGroup = [&] {
        const auto changed = std::exchange(group, {});
        if (changed.files.isEmpty())
            return;
        const auto id = u"files."_s + changed.first;
        expandable.insert(id);
        entries.append(QVariantMap { { u"id"_s, id }, { u"kind"_s, u"fileBatch"_s }, { u"count"_s, changed.files.size() },
            { u"added"_s, changed.added }, { u"removed"_s, changed.removed }, { u"files"_s, changed.files } });
    };
    qsizetype batch = 0;
    for (qsizetype index = 0; index < items.size(); ++index) {
        const auto& item = items.at(index);
        if (batch < batches.size() && index == batches.at(batch).toObject().value(u"end"_s).toInt()) {
            closeGroup();
            ++batch;
        }
        const bool batched = batch < batches.size() && index >= batches.at(batch).toObject().value(u"start"_s).toInt();
        if (kindOf(item) == "reasoning"_L1 && !wordsOf(item).isEmpty())
            thoughts.append(wordsOf(item));
        if (kindOf(item) != "tool"_L1)
            continue;
        const auto step = text(item, "id");
        const auto tool = toolOf(item);
        const auto shape = text(detailOf(tool), "kind");
        if (shape == "plan"_L1 || shape == "agent"_L1)
            kept.insert(step + (shape == "plan"_L1 ? ".plan"_L1 : ".said"_L1));
        const auto shown = chatStep(item, m_thread);
        if (firstFailed.isEmpty() && shown.value(u"indicator"_s) == "failed"_L1)
            firstFailed = step;
        if (firstHelper.isEmpty() && text(tool, "kind") == "agent"_L1)
            firstHelper = step;
        if (shown.value(u"opens"_s).toBool())
            expandable.insert(step);
        pictures.add(shown.value(u"pictures"_s).toList());
        if (const auto name = shown.value(u"pictureReference"_s).toString(); !name.isEmpty() && !named.contains(name))
            named.append(name);
        if (shape == "change"_L1 && text(tool, "state") == "done"_L1) {
            const auto files = shown.value(u"detail"_s).toMap().value(u"files"_s).toList();
            changes.add(step, files);
            if (batched)
                group.add(step, files);
        }
        if (batched)
            continue;
        if (shape == "command"_L1 && active(tool))
            written.insert(step, { .line = lines.size(), .entry = entries.size() });
        entries.append(shown);
    }
    closeGroup();
    album.add(pictures.pictures);
    const bool asking = trail.value(u"asking"_s).toBool();
    const auto steps = trail.value(u"steps"_s).toInt();
    const auto failed = trail.value(u"failed"_s).toInt();
    const auto took = trail.value(u"ms"_s).toInteger();
    line.insert({ { u"summary"_s, asking ? QCoreApplication::translate("ChatStep", "Needs your answer")
                                         : ChatWords::trail(steps, trail.value(u"decisions"_s).toInt()) },
        { u"stepsCount"_s, steps }, { u"failedCount"_s, failed }, { u"helpersCount"_s, trail.value(u"helpers"_s).toInt() },
        { u"duration"_s, took >= 1000 ? ChatWords::duration(took) : QString {} }, { u"reasoning"_s, thoughts },
        { u"pictures"_s, pictures.pictures }, { u"pictureFiles"_s, named.join(u" · "_s) }, { u"changedFiles"_s, changes.files },
        { u"changedAdded"_s, changes.added }, { u"changedRemoved"_s, changes.removed }, { u"firstFailed"_s, firstFailed },
        { u"firstHelper"_s, firstHelper }, { u"railEntries"_s, entries } });
    if (asking || failed)
        line.insert(u"indicator"_s, asking ? u"question"_s : u"failed"_s);
}

}
