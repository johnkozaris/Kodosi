#include "presentation/dosi/DosiModel.hpp"
#include "presentation/sessions/SessionCatalogModel.hpp"
#include "presentation/chat/ChatWords.hpp"
#include "presentation/dosi/DosiItem.hpp"
#include "presentation/dosi/DosiWords.hpp"

#include <QDateTime>
#include <QHash>
#include <QJsonArray>

using namespace Qt::StringLiterals;

namespace kodosi {
using namespace dosi;

QVariantMap DosiModel::place(const QString& itemId) const
{
    const auto place = m_places.value(itemId);
    const auto* session = place.isEmpty() ? nullptr : m_sessions.session(text(place, "session"));
    if (!session)
        return {};
    QVariantMap shown { { u"canvasId"_s, session->id }, { u"computerId"_s, session->hostDeviceId }, { u"key"_s, text(place, "key") } };
    if (place.contains("name"_L1))
        shown.insert(u"name"_s, text(place, "name"));
    return shown;
}

QVariantMap DosiModel::step(const QJsonObject& item) const
{
    const auto tool = body(item);
    const auto kind = tool["target"_L1]["kind"_L1].toString();
    const auto value = tool["target"_L1]["value"_L1].toString();
    const auto action = text(tool, "action");
    const auto status = text(tool, "status");
    static const QStringList openable { u"terminal"_s, u"project"_s, u"terminals"_s, u"url"_s };
    const auto id = idOf(item);
    const auto place = this->place(id);
    const bool onCanvas = !place.isEmpty();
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
        if (const auto note = content["fromNote"_L1]; note.isObject())
            shown.insert(u"fromNote"_s, note.toVariant());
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

QVariantMap DosiModel::workRow(const QList<QJsonObject>& items, const QJsonObject& work, bool starts) const
{
    const auto& first = items.first();
    QHash<QString, QVariantMap> tools;
    QVariantList steps;
    int stepCount = 0;
    QStringList thoughts;
    QVariantList decisions;
    for (const auto& item : items) {
        const auto content = body(item);
        const auto kind = text(content, "kind");
        if (kind == "reasoning"_L1) {
            thoughts.append(text(content, "text"));
        } else if (kind == "tool"_L1) {
            const auto shown = step(item);
            tools.insert(idOf(item), shown);
            ++stepCount;
            steps.append(shown);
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
        for (const auto& id : work[field].toArray()) {
            if (const auto tool = tools.constFind(id.toString()); tool != tools.cend())
                list.append(shape(*tool));
        }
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
        { u"duration"_s, !running && seconds > 0 ? ChatWords::duration(seconds * 1000) : QString {} } };
}

QVariantList DosiModel::rows() const
{
    QHash<QString, qsizetype> known;
    for (qsizetype i = 0; i < m_items.size(); ++i)
        known.insert(idOf(m_items.at(i)), i);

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
    for (const auto& line : m_lines) {
        const auto kind = text(line, "kind");
        // This app keeps the actions of a message in its menu, so it needs no footer.
        if (kind == "footer"_L1)
            continue;
        // The thread can begin in the middle of what the runtime has. Its earlier lines come with their items.
        QList<QJsonObject> held;
        for (const auto& id : line["items"_L1].toArray()) {
            if (const auto item = known.constFind(id.toString()); item != known.cend())
                held.append(m_items.at(*item));
        }
        if (held.isEmpty())
            continue;
        const auto start = text(line, "start");
        if (const auto item = known.constFind(start); item != known.cend())
            divide(*item);
        const bool file = kind == "file"_L1;
        auto entry = kind == "work"_L1 ? workRow(held, line["work"_L1].toObject(), !start.isEmpty())
                                       : row(held.first(), !start.isEmpty(), file ? place(idOf(held.first())) : QVariantMap {});
        entry.insert(u"canvas"_s, text(line, "canvas"));
        if (file) {
            QStringList outputs;
            for (const auto& shown : std::as_const(held))
                outputs.append(text(body(shown), "output"));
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
    if (!alwaysNotify && next == m_thread.values() && questions == m_terminalQuestions)
        return;
    showRows(next);
    m_terminalQuestions = questions;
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
        } else if (kind == "person"_L1) {
            parts.insert(id + u".note"_s);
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
