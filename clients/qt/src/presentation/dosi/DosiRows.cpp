#include "presentation/dosi/DosiModel.hpp"
#include "presentation/ProjectsModel.hpp"
#include "presentation/SessionCatalogModel.hpp"
#include "presentation/Workspace.hpp"
#include "presentation/chat/ChatWords.hpp"
#include "presentation/dosi/DosiItem.hpp"
#include "presentation/dosi/DosiWords.hpp"
#include "runtime/RuntimeBridge.hpp"

#include <QJsonArray>
#include <QJsonDocument>
#include <kodosi_runtime.h>

namespace kodosi {
using namespace dosi;

QVariantMap DosiModel::present(const QVariantMap& item) const
{
    const auto tool = bodyOf(item);
    const auto target = tool.value(QStringLiteral("target")).toMap();
    const auto targetKind = target.value(QStringLiteral("kind")).toString();
    const auto targetValue = target.value(QStringLiteral("value")).toString();
    const auto action = tool.value(QStringLiteral("action")).toString();
    const auto progress = tool.value(QStringLiteral("status")).toString();
    static const QStringList openable { QStringLiteral("terminal"), QStringLiteral("project"),
        QStringLiteral("terminals"), QStringLiteral("url") };
    const auto destination = confirmedCanvas(item);
    const bool onCanvas = !destination.isEmpty();
    const auto id = idOf(item);
    QVariantMap shown { { QStringLiteral("itemKind"), QStringLiteral("tool") }, { QStringLiteral("id"), id },
        { QStringLiteral("item"), id }, { QStringLiteral("action"), action },
        { QStringLiteral("status"), progress }, { QStringLiteral("running"), progress == QStringLiteral("running") },
        { QStringLiteral("text"), tool.value(QStringLiteral("text")).toString() },
        { QStringLiteral("output"), tool.value(QStringLiteral("output")).toString() },
        { QStringLiteral("hasOutput"), !tool.value(QStringLiteral("output")).isNull() },
        { QStringLiteral("targetKind"), targetKind }, { QStringLiteral("targetValue"), targetValue },
        { QStringLiteral("receipt"), tool.value(QStringLiteral("words")).toMap().value(QStringLiteral("step")) },
        { QStringLiteral("icon"), DosiWords::icon(action) },
        { QStringLiteral("openable"), onCanvas || openable.contains(targetKind) }, { QStringLiteral("onCanvas"), onCanvas } };
    shown.insert(destination);
    const bool terminal = targetKind == QStringLiteral("terminal");
    if (terminal || targetKind == QStringLiteral("project")) {
        const auto entry = referredEntry(terminal ? m_sessions.sessions() : m_workspace.m_projects.projects(), targetValue);
        shown.insert(terminal ? QStringLiteral("sessionId") : QStringLiteral("projectId"), idOf(entry));
        shown.insert(QStringLiteral("targetName"), entry.value(QStringLiteral("name")).toString());
    }
    return shown;
}

QVariantMap DosiModel::row(const QVariantMap& item, bool starts, const QVariantMap& file) const
{
    const auto id = idOf(item);
    const auto content = bodyOf(item);
    const auto type = content.value(QStringLiteral("kind")).toString();
    QVariantMap shown { { QStringLiteral("id"), id }, { QStringLiteral("turn"), turnOf(item) },
        { QStringLiteral("starts"), starts }, { QStringLiteral("kind"), type },
        { QStringLiteral("computer"), item.value(QStringLiteral("computer")).toString() } };
    if (!file.isEmpty()) {
        shown.insert(file);
        shown.insert(QStringLiteral("kind"), QStringLiteral("canvasFile"));
        const auto output = content.value(QStringLiteral("output")).toString();
        if (!output.isEmpty())
            shown.insert(QStringLiteral("outputs"), QStringList { output });
        return shown;
    }
    if (type == QStringLiteral("question")) {
        const auto reference = content.value(QStringLiteral("terminal")).toString();
        shown.insert(QStringLiteral("question"), content.value(QStringLiteral("question")).toString());
        shown.insert(QStringLiteral("options"), content.value(QStringLiteral("options")).toStringList());
        shown.insert(QStringLiteral("multiple"), content.value(QStringLiteral("multiple")).toBool());
        shown.insert(QStringLiteral("sessionId"), terminalId(reference));
        return shown;
    }
    shown.insert(QStringLiteral("text"), content.value(QStringLiteral("text")).toString());
    shown.insert(QStringLiteral("live"), content.value(QStringLiteral("live")).toBool());
    if (type == QStringLiteral("person")) {
        QStringList files;
        for (const auto& file : content.value(QStringLiteral("attachments")).toList())
            files.append(file.toMap().value(QStringLiteral("name")).toString());
        shown.insert(QStringLiteral("files"), files);
        for (const auto& ask : m_snapshot.value(QStringLiteral("asks")).toArray()) {
            const auto waiting = ask.toObject();
            if (waiting.value(QStringLiteral("item")).toString() == id) {
                shown.insert(QStringLiteral("waiting"),
                    waiting.value(QStringLiteral("computer")).toObject().value(QStringLiteral("name")).toString());
                shown.insert(QStringLiteral("cancellation"), waiting.value(QStringLiteral("cancellation")).toString());
            }
        }
    }
    if (type == QStringLiteral("reasoning"))
        shown.insert(QStringLiteral("seconds"),
            content.value(QStringLiteral("seconds")).isNull() ? -1 : content.value(QStringLiteral("seconds")).toInt());
    if (type == QStringLiteral("notice"))
        shown.insert(QStringLiteral("tone"), content.value(QStringLiteral("tone")).toString());
    return shown;
}

QVariantMap DosiModel::workRow(const QJsonArray& indices, const QJsonObject& work, bool starts) const
{
    const auto first = m_items.at(indices.first().toInteger()).toMap();
    // Work offsets also count thoughts, text and questions. Only tool slots need a presentation here.
    QList<QVariantMap> tools(indices.size());
    QVariantList steps;
    int stepCount = 0;
    QStringList thoughts;
    QVariantList decisions;
    for (qsizetype i = 0; i < indices.size(); ++i) {
        const auto item = m_items.at(indices.at(i).toInteger()).toMap();
        const auto content = bodyOf(item);
        const auto kind = content.value(QStringLiteral("kind")).toString();
        if (kind == QStringLiteral("reasoning")) {
            thoughts.append(content.value(QStringLiteral("text")).toString());
        } else if (kind == QStringLiteral("tool")) {
            tools[i] = present(item);
            ++stepCount;
            steps.append(tools.at(i));
        } else if (kind == QStringLiteral("text")) {
            steps.append(QVariantMap { { QStringLiteral("itemKind"), kind }, { QStringLiteral("id"), idOf(item) },
                { QStringLiteral("text"), content.value(QStringLiteral("text")) } });
        } else if (kind == QStringLiteral("question")) {
            const auto chosen = content.value(QStringLiteral("answer")).toStringList();
            QVariantMap decision { { QStringLiteral("itemKind"), kind }, { QStringLiteral("id"), idOf(item) },
                { QStringLiteral("question"), content.value(QStringLiteral("question")) },
                { QStringLiteral("answered"), chosen.isEmpty() ? tr("not answered") : chosen.join(QStringLiteral(", ")) },
                { QStringLiteral("skipped"), chosen.isEmpty() } };
            decisions.append(decision);
            steps.append(decision);
        }
    }

    QVariantList marks;
    for (const auto& offset : work.value(QStringLiteral("marks")).toArray())
        marks.append(tools.at(offset.toInteger()));
    QVariantList touched;
    for (const auto& offset : work.value(QStringLiteral("touched")).toArray()) {
        const auto& tool = tools.at(offset.toInteger());
        const auto value = tool.value(QStringLiteral("targetValue")).toString();
        const auto name = tool.value(QStringLiteral("targetName")).toString();
        touched.append(QVariantMap { { QStringLiteral("kind"), tool.value(QStringLiteral("targetKind")) },
            { QStringLiteral("value"), value }, { QStringLiteral("label"), name.isEmpty() ? value : name },
            { QStringLiteral("sessionId"), tool.value(QStringLiteral("sessionId")).toString() },
            { QStringLiteral("projectId"), tool.value(QStringLiteral("projectId")).toString() }, { QStringLiteral("tool"), tool } });
    }
    QVariantList changedFiles;
    for (const auto& offset : work.value(QStringLiteral("edits")).toArray()) {
        const auto& tool = tools.at(offset.toInteger());
        changedFiles.append(QVariantMap { { QStringLiteral("id"), idOf(tool) },
            { QStringLiteral("path"), tool.value(QStringLiteral("targetValue")) },
            { QStringLiteral("action"), tool.value(QStringLiteral("action")) } });
    }
    const auto seconds = work.value(QStringLiteral("seconds")).toInteger();
    const bool running = work.value(QStringLiteral("running")).toBool();
    const auto summary = running ? work.value(QStringLiteral("summary")).toString() : QString {};
    return {
        { QStringLiteral("id"), QStringLiteral("work.") + idOf(first) },
        { QStringLiteral("turn"), turnOf(first) },
        { QStringLiteral("starts"), starts },
        { QStringLiteral("kind"), QStringLiteral("work") },
        { QStringLiteral("computer"), first.value(QStringLiteral("computer")).toString() },
        { QStringLiteral("steps"), steps },
        { QStringLiteral("marks"), marks },
        { QStringLiteral("touched"), touched },
        { QStringLiteral("thoughts"), thoughts },
        { QStringLiteral("decisions"), decisions },
        { QStringLiteral("changedFiles"), changedFiles },
        { QStringLiteral("stepCount"), stepCount > 0 ? stepCount : static_cast<int>(steps.size()) },
        { QStringLiteral("failedCount"), work.value(QStringLiteral("failed")).toInt() },
        { QStringLiteral("running"), running },
        { QStringLiteral("summary"), summary.isEmpty() ? ChatWords::trail(stepCount, static_cast<int>(decisions.size())) : summary },
        { QStringLiteral("duration"), !running && seconds > 0 ? QString::number(seconds) + QLatin1Char('s') : QString {} },
    };
}

QVariantList DosiModel::buildRows(const QDateTime& now) const
{
    QVariantList result;
    QJsonArray entries;
    QHash<qsizetype, QVariantMap> files;
    for (const auto& value : m_items) {
        const auto item = value.toMap();
        const auto body = bodyOf(item);
        const auto kind = body.value(QStringLiteral("kind")).toString();
        QJsonObject entry {
            { QStringLiteral("turn"), turnOf(item) },
            { QStringLiteral("at"), item.value(QStringLiteral("at")).toLongLong() },
            { QStringLiteral("computer"), optional(item.value(QStringLiteral("computer")).toString()) },
            { QStringLiteral("kind"), kind },
        };
        if (kind == QStringLiteral("text") || kind == QStringLiteral("reasoning")) {
            entry.insert(QStringLiteral("empty"), body.value(QStringLiteral("text")).toString().isEmpty());
            entry.insert(QStringLiteral("live"), body.value(QStringLiteral("live")).toBool());
            if (const auto seconds = body.value(QStringLiteral("seconds")); !seconds.isNull())
                entry.insert(QStringLiteral("seconds"), seconds.toLongLong());
        } else if (kind == QStringLiteral("question")) {
            entry.insert(QStringLiteral("answered"), !body.value(QStringLiteral("answer")).isNull());
        } else if (kind == QStringLiteral("tool")) {
            entry.insert(QStringLiteral("status"), optional(body.value(QStringLiteral("status")).toString()));
            entry.insert(QStringLiteral("action"), optional(body.value(QStringLiteral("action")).toString()));
            const auto target = body.value(QStringLiteral("target")).toMap();
            const auto targetKind = target.value(QStringLiteral("kind")).toString();
            if (!targetKind.isEmpty())
                entry.insert(QStringLiteral("target"), QJsonArray { targetKind, target.value(QStringLiteral("value")).toString() });
            if (const auto file = confirmedCanvas(item); file.contains(QStringLiteral("name"))) {
                files.insert(entries.size(), file);
                entry.insert(QStringLiteral("file"), QJsonArray { file.value(QStringLiteral("canvasId")).toString(),
                    file.value(QStringLiteral("key")).toString() });
            }
        }
        entries.append(entry);
    }
    const auto input = QJsonDocument(entries).toJson(QJsonDocument::Compact);
    const auto answer = runtimeAnswer([&](std::uint8_t* out, std::uintptr_t capacity) {
        return kodosi_dosi_rows(runtimeBytes(input), runtimeSize(input), busy(), out, capacity);
    }, input.size());
    if (!answer)
        return result;

    QString shownDivider;
    const auto emitDivider = [&](qsizetype index) {
        const auto item = m_items.at(index).toMap();
        const auto previous = index > 0 ? m_items.at(index - 1) : QVariant {};
        const auto at = QDateTime::fromMSecsSinceEpoch(item.value(QStringLiteral("at")).toLongLong());
        const auto before = previous.isValid()
            ? QDateTime::fromMSecsSinceEpoch(previous.toMap().value(QStringLiteral("at")).toLongLong())
            : QDateTime {};
        if (!previous.isValid() || before.date() != at.date() || before.msecsTo(at) >= 3600 * 1000) {
            const auto label = DosiWords::day(at, now);
            if (label != shownDivider) {
                result.append(QVariantMap { { QStringLiteral("id"), QStringLiteral("divider.") + idOf(item) },
                    { QStringLiteral("kind"), QStringLiteral("divider") }, { QStringLiteral("label"), label } });
                shownDivider = label;
            }
        }
    };

    const auto rows = QJsonDocument::fromJson(*answer).array();
    for (const auto& value : rows) {
        const auto line = value.toObject();
        const auto kind = line.value(QStringLiteral("kind")).toString();
        // Qt keeps message actions in its context menu, without a separate footer.
        if (kind == QStringLiteral("footer"))
            continue;
        const auto start = line.value(QStringLiteral("start")).toInteger(-1);
        const bool starts = start >= 0;
        if (starts)
            emitDivider(start);
        const auto indices = line.value(QStringLiteral("items")).toArray();
        if (kind == QStringLiteral("work")) {
            result.append(workRow(indices, line.value(QStringLiteral("work")).toObject(), starts));
        } else {
            const auto index = indices.first().toInteger();
            auto entry = row(m_items.at(index).toMap(), starts, files.value(index));
            if (indices.size() > 1) {
                auto outputs = entry.value(QStringLiteral("outputs")).toStringList();
                for (qsizetype i = 1; i < indices.size(); ++i) {
                    const auto content = bodyOf(m_items.at(indices.at(i).toInteger()));
                    const auto output = content.value(QStringLiteral("output")).toString();
                    if (!output.isEmpty())
                        outputs.append(output);
                }
                entry.insert(QStringLiteral("outputs"), outputs);
            }
            result.append(entry);
        }
    }
    return result;
}
}
