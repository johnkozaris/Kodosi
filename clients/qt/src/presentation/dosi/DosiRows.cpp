#include "presentation/dosi/DosiModel.hpp"
#include "presentation/DesktopStateModel.hpp"
#include "presentation/SessionCatalogModel.hpp"
#include "presentation/chat/ChatWords.hpp"
#include "presentation/dosi/DosiItem.hpp"
#include "presentation/dosi/DosiWords.hpp"
#include "runtime/RuntimeCall.hpp"

#include <QDateTime>
#include <QHash>
#include <QJsonArray>
#include <QJsonDocument>
#include <kodosi_runtime.h>

using namespace Qt::StringLiterals;

namespace kodosi {
using namespace dosi;

QVariantMap DosiModel::confirmedCanvas(const QJsonObject& item) const
{
    const auto content = body(item);
    const auto target = content["target"_L1]["canvas"_L1].toObject();
    const auto key = text(target, "key");
    const auto device = text(target, "device");
    if (key.isEmpty() || text(content, "action") != "show"_L1 || (device.isEmpty() && !text(item, "computer").isEmpty()))
        return {};
    const auto* session = m_sessions.dosiCanvas(device);
    if (!session)
        return {};
    QVariantMap place { { u"canvasId"_s, session->id }, { u"computerId"_s, session->hostDeviceId }, { u"key"_s, key } };
    if (key == "browser"_L1 || key == "screen"_L1)
        return session->canvas.contains(key) ? place : QVariantMap {};
    if (text(content, "status") != "done"_L1)
        return {};
    for (const auto& entry : session->canvas["items"_L1].toArray()) {
        const auto file = entry.toObject();
        if (text(file, "key") == key && !file["missing"_L1].toBool()) {
            place.insert(u"name"_s, text(file, "name"));
            return place;
        }
    }
    return {};
}

QVariantMap DosiModel::step(const QJsonObject& item) const
{
    const auto tool = body(item);
    const auto kind = tool["target"_L1]["kind"_L1].toString();
    const auto value = tool["target"_L1]["value"_L1].toString();
    const auto action = text(tool, "action");
    const auto status = text(tool, "status");
    static const QStringList openable { u"terminal"_s, u"project"_s, u"terminals"_s, u"url"_s };
    const auto place = confirmedCanvas(item);
    const bool onCanvas = !place.isEmpty();
    const auto id = idOf(item);
    QVariantMap shown { { u"itemKind"_s, u"tool"_s }, { u"id"_s, id }, { u"item"_s, id }, { u"action"_s, action },
        { u"status"_s, status }, { u"running"_s, status == "running"_L1 }, { u"text"_s, text(tool, "text") },
        { u"output"_s, text(tool, "output") }, { u"hasOutput"_s, tool["output"_L1].isString() }, { u"targetKind"_s, kind },
        { u"targetValue"_s, value }, { u"receipt"_s, tool["words"_L1]["step"_L1].toVariant() },
        { u"icon"_s, DosiWords::icon(action) }, { u"openable"_s, onCanvas || openable.contains(kind) }, { u"onCanvas"_s, onCanvas } };
    shown.insert(place);
    if (kind == "terminal"_L1 || kind == "project"_L1) {
        const auto [entry, name] = named(kind, value);
        shown.insert(kind == "terminal"_L1 ? u"sessionId"_s : u"projectId"_s, entry);
        shown.insert(u"targetName"_s, name);
    }
    return shown;
}

QVariantMap DosiModel::row(const QJsonObject& item, bool starts, const QVariantMap& file) const
{
    const auto id = idOf(item);
    const auto content = body(item);
    const auto kind = text(content, "kind");
    QVariantMap shown { { u"id"_s, id }, { u"turn"_s, turnOf(item) }, { u"starts"_s, starts }, { u"kind"_s, kind },
        { u"computer"_s, text(item, "computer") } };
    if (!file.isEmpty()) {
        shown.insert(file);
        shown.insert(u"kind"_s, u"canvasFile"_s);
        return shown;
    }
    if (kind == "question"_L1) {
        shown.insert({ { u"question"_s, text(content, "question") }, { u"options"_s, content["options"_L1].toVariant().toStringList() },
            { u"multiple"_s, content["multiple"_L1].toBool() },
            { u"sessionId"_s, named(u"terminal"_s, text(content, "terminal")).id } });
        return shown;
    }
    shown.insert({ { u"text"_s, text(content, "text") }, { u"live"_s, content["live"_L1].toBool() } });
    if (kind == "person"_L1) {
        QStringList files;
        for (const auto& attachment : content["attachments"_L1].toArray())
            files.append(attachment["name"_L1].toString());
        shown.insert(u"files"_s, files);
        for (const auto& ask : m_snapshot["asks"_L1].toArray()) {
            if (ask["item"_L1].toString() == id)
                shown.insert({ { u"waiting"_s, ask["computer"_L1]["name"_L1].toString() },
                    { u"cancellation"_s, ask["cancellation"_L1].toString() } });
        }
    }
    if (kind == "reasoning"_L1)
        shown.insert(u"seconds"_s, content["seconds"_L1].toInt(-1));
    if (kind == "notice"_L1)
        shown.insert(u"tone"_s, text(content, "tone"));
    return shown;
}

QVariantMap DosiModel::workRow(const QJsonArray& indices, const QJsonObject& work, bool starts) const
{
    const auto& first = m_items.at(indices.first().toInteger());
    // Work offsets also count thoughts, text and questions. Only tool slots need a step here.
    QList<QVariantMap> tools(indices.size());
    QVariantList steps;
    int stepCount = 0;
    QStringList thoughts;
    QVariantList decisions;
    for (qsizetype i = 0; i < indices.size(); ++i) {
        const auto& item = m_items.at(indices.at(i).toInteger());
        const auto content = body(item);
        const auto kind = text(content, "kind");
        if (kind == "reasoning"_L1) {
            thoughts.append(text(content, "text"));
        } else if (kind == "tool"_L1) {
            tools[i] = step(item);
            ++stepCount;
            steps.append(tools.at(i));
        } else if (kind == "text"_L1) {
            steps.append(QVariantMap { { u"itemKind"_s, kind }, { u"id"_s, idOf(item) }, { u"text"_s, text(content, "text") } });
        } else if (kind == "question"_L1) {
            const auto chosen = content["answer"_L1].toVariant().toStringList();
            const QVariantMap decision { { u"itemKind"_s, kind }, { u"id"_s, idOf(item) }, { u"question"_s, text(content, "question") },
                { u"answered"_s, chosen.isEmpty() ? tr("not answered") : chosen.join(u", "_s) }, { u"skipped"_s, chosen.isEmpty() } };
            decisions.append(decision);
            steps.append(decision);
        }
    }
    const auto each = [&](QLatin1StringView field, const auto& shape) {
        QVariantList list;
        for (const auto& offset : work[field].toArray())
            list.append(shape(tools.at(offset.toInteger())));
        return list;
    };
    const auto marks = each("marks"_L1, [](const QVariantMap& tool) { return tool; });
    const auto touched = each("touched"_L1, [](const QVariantMap& tool) {
        const auto value = tool.value(u"targetValue"_s).toString();
        const auto name = tool.value(u"targetName"_s).toString();
        return QVariantMap { { u"kind"_s, tool.value(u"targetKind"_s) }, { u"value"_s, value }, { u"label"_s, name.isEmpty() ? value : name },
            { u"tool"_s, tool } };
    });
    const auto changedFiles = each("edits"_L1, [](const QVariantMap& tool) {
        return QVariantMap { { u"id"_s, tool.value(u"id"_s) }, { u"path"_s, tool.value(u"targetValue"_s) },
            { u"action"_s, tool.value(u"action"_s) } };
    });
    const auto seconds = work["seconds"_L1].toInteger();
    const bool running = work["running"_L1].toBool();
    const auto summary = running ? text(work, "summary") : QString {};
    return { { u"id"_s, u"work."_s + idOf(first) }, { u"turn"_s, turnOf(first) }, { u"starts"_s, starts }, { u"kind"_s, u"work"_s },
        { u"computer"_s, text(first, "computer") }, { u"steps"_s, steps }, { u"marks"_s, marks }, { u"touched"_s, touched },
        { u"thoughts"_s, thoughts }, { u"decisions"_s, decisions }, { u"changedFiles"_s, changedFiles },
        { u"stepCount"_s, stepCount > 0 ? stepCount : static_cast<int>(steps.size()) }, { u"failedCount"_s, work["failed"_L1].toInt() },
        { u"running"_s, running },
        { u"summary"_s, summary.isEmpty() ? ChatWords::trail(stepCount, static_cast<int>(decisions.size())) : summary },
        { u"duration"_s, !running && seconds > 0 ? QString::number(seconds) + u's' : QString {} } };
}

QVariantList DosiModel::rows() const
{
    QJsonArray entries;
    QHash<qsizetype, QVariantMap> files;
    for (const auto& item : m_items) {
        const auto content = body(item);
        const auto kind = text(content, "kind");
        QJsonObject entry { { u"turn"_s, item["turn"_L1] }, { u"at"_s, item["at"_L1] }, { u"computer"_s, item["computer"_L1] },
            { u"kind"_s, kind } };
        if (kind == "text"_L1 || kind == "reasoning"_L1) {
            entry.insert("empty"_L1, text(content, "text").isEmpty());
            entry.insert("live"_L1, content["live"_L1].toBool());
            entry.insert("seconds"_L1, content["seconds"_L1]);
        } else if (kind == "question"_L1) {
            entry.insert("answered"_L1, !openQuestion(content));
        } else if (kind == "tool"_L1) {
            entry.insert("status"_L1, content["status"_L1]);
            entry.insert("action"_L1, content["action"_L1]);
            if (const auto target = content["target"_L1].toObject(); !target.isEmpty())
                entry.insert("target"_L1, QJsonArray { target["kind"_L1], text(target, "value") });
            if (const auto place = confirmedCanvas(item); place.contains(u"name"_s)) {
                files.insert(entries.size(), place);
                entry.insert("file"_L1, QJsonArray { place.value(u"canvasId"_s).toString(), place.value(u"key"_s).toString() });
            }
        }
        entries.append(entry);
    }
    const auto input = QJsonDocument(entries).toJson(QJsonDocument::Compact);
    const auto answer = runtimeAnswer(
        [&](std::uint8_t* out, std::uintptr_t capacity) {
            return kodosi_dosi_rows(runtimeBytes(input), runtimeSize(input), busy(), out, capacity);
        },
        input.size());
    if (!answer)
        return {};

    QVariantList rows;
    const auto now = QDateTime::currentDateTime();
    const auto timeOf = [this](qsizetype index) { return QDateTime::fromMSecsSinceEpoch(m_items.at(index)["at"_L1].toInteger()); };
    QString shownDay;
    const auto divide = [&](qsizetype index) {
        const auto at = timeOf(index);
        const auto before = index > 0 ? timeOf(index - 1) : QDateTime {};
        if (before.isValid() && before.date() == at.date() && before.msecsTo(at) < 3600 * 1000)
            return;
        if (const auto day = DosiWords::day(at, now); std::exchange(shownDay, day) != day)
            rows.append(QVariantMap { { u"id"_s, u"divider."_s + idOf(m_items.at(index)) }, { u"kind"_s, u"divider"_s }, { u"label"_s, day } });
    };
    for (const auto& value : QJsonDocument::fromJson(*answer).array()) {
        const auto line = value.toObject();
        // This app keeps the actions of a message in its menu, so it needs no footer.
        if (text(line, "kind") == "footer"_L1)
            continue;
        const auto start = line["start"_L1].toInteger(-1);
        if (start >= 0)
            divide(start);
        const auto indices = line["items"_L1].toArray();
        if (text(line, "kind") == "work"_L1) {
            rows.append(workRow(indices, line["work"_L1].toObject(), start >= 0));
            continue;
        }
        const auto index = indices.first().toInteger();
        auto entry = row(m_items.at(index), start >= 0, files.value(index));
        if (files.contains(index)) {
            QStringList outputs;
            for (const auto& shown : indices)
                outputs.append(text(body(m_items.at(shown.toInteger())), "output"));
            outputs.removeAll(QString {});
            entry.insert(u"outputs"_s, outputs);
        }
        rows.append(entry);
    }
    return rows;
}

void DosiModel::rebuild(bool alwaysNotify)
{
    const auto next = rows();
    QVariantMap questions;
    for (const auto& item : std::as_const(m_items)) {
        const auto content = body(item);
        const auto session = openQuestion(content) ? named(u"terminal"_s, text(content, "terminal")).id : QString {};
        if (!session.isEmpty())
            questions.insert(session, QVariantMap { { u"item"_s, idOf(item) }, { u"question"_s, text(content, "question") },
                { u"options"_s, content["options"_L1].toVariant().toStringList() }, { u"multiple"_s, content["multiple"_L1].toBool() } });
    }
    const auto seen = shown() && !m_items.isEmpty() ? turnOf(m_items.last()) : m_seenTurn;
    if (!alwaysNotify && next == m_thread.values() && questions == m_terminalQuestions && seen == m_seenTurn)
        return;
    showRows(next);
    m_terminalQuestions = questions;
    m_seenTurn = seen;
    emit changed();
}

bool DosiModel::grow(const QJsonObject& item)
{
    const auto place = m_thread.indexOfKey(idOf(item));
    auto shown = m_thread.value(place).toMap();
    const auto kind = kindOf(item);
    if (place < 0 || shown.value(u"kind"_s) != kind)
        return false;
    const auto words = text(body(item), "text");
    if (kind == "text"_L1)
        m_thread.show(idOf(item), words);
    shown.insert(u"text"_s, words);
    m_thread.setValue(place, shown);
    return true;
}

void DosiModel::showRows(const QVariantList& rows)
{
    QSet<QString> prose;
    QSet<QString> parts;
    for (const auto& value : rows) {
        const auto row = value.toMap();
        const auto id = row.value(u"id"_s).toString();
        const auto kind = row.value(u"kind"_s).toString();
        parts.insert(id);
        if (kind == "text"_L1) {
            prose.insert(id);
            m_thread.show(id, row.value(u"text"_s).toString());
        } else if (kind == "work"_L1) {
            for (const auto part : { ".rail"_L1, ".thought"_L1, ".decisions"_L1, ".files"_L1 })
                parts.insert(id + part);
            for (const auto& step : row.value(u"steps"_s).toList())
                parts.insert(step.toMap().value(u"id"_s).toString());
        }
    }
    m_thread.setValues(rows);
    m_thread.retain(prose);
    m_thread.closeAllBut(parts);
}
}
