#include "presentation/sessions/StageModel.hpp"
#include "presentation/AppWindows.hpp"
#include "presentation/canvas/CanvasModel.hpp"
#include "presentation/sessions/SessionCatalogModel.hpp"
#include "runtime/RuntimeCall.hpp"

#include <QSettings>

#include <algorithm>
#include <kodosi_runtime.h>
#include <utility>

using namespace Qt::StringLiterals;

namespace kodosi {
namespace {

QJsonObject act(const QString& type, const QString& id = {}, QJsonObject with = {})
{
    with.insert("type"_L1, type);
    if (!id.isEmpty())
        with.insert("id"_L1, id);
    return with;
}

QStringList strings(const QJsonValue& list)
{
    return list.toVariant().toStringList();
}

QJsonValue orNull(const QString& text)
{
    return text.isEmpty() ? QJsonValue() : QJsonValue(text);
}

bool holds(const QJsonArray& effects, QLatin1StringView type)
{
    return std::ranges::any_of(effects, [type](const auto& effect) { return effect["type"_L1] == type; });
}

/// The sessions that the effects of a type name.
QStringList named(const QJsonArray& effects, QLatin1StringView type)
{
    QStringList ids;
    for (const auto& effect : effects) {
        if (effect["type"_L1] != type)
            continue;
        if (const auto id = effect["id"_L1].toString(); !id.isEmpty())
            ids.append(id);
        ids.append(strings(effect["ids"_L1]));
    }
    return ids;
}

}

StageModel::StageModel(QSettings& settings, SessionCatalogModel& sessions, CanvasModel& canvas, const AppWindows& windows)
    : m_settings(settings)
    , m_sessions(sessions)
    , m_canvasModel(canvas)
    , m_windows(windows)
    , m_mode(settings.value(u"window/stageLayout"_s, u"focus"_s).toString() == "grid"_L1 ? Grid : Focus)
    , m_groupsUnreads(settings.value(u"window/groupUnreads"_s, false).toBool())
{
    m_stage.insert("layout"_L1, m_mode == Grid ? u"grid"_s : u"single"_s);
    connect(&sessions, &SessionCatalogModel::received, this, &StageModel::followSessions);
    connect(&sessions, &SessionCatalogModel::attentionChanged, this, [this] {
        if (m_groupsUnreads)
            updateUnreads();
    });
}

bool StageModel::show(const QString& id)
{
    const auto* session = m_sessions.session(id);
    if (!session || !session->canOpen)
        return false;
    m_listed.reset();
    const auto effects = step(showing(id));
    if (m_staged.contains(id))
        return true;
    if (holds(effects, "full"_L1))
        emit failed(tr("Six sessions are open. Minimize one to open another."));
    return false;
}

bool StageModel::hasRoom(const QString& id) const
{
    return !holds(runtimeStep(kodosi_stage_step, m_stage, showing(id))["effects"_L1].toArray(), "full"_L1);
}

bool StageModel::roomFor(const QString& id)
{
    if (hasRoom(id))
        return true;
    emit failed(tr("Six sessions are open. Minimize one to open another."));
    return false;
}

bool StageModel::select(const QString& id)
{
    if (!m_staged.contains(id))
        return show(id);
    step(act(u"select"_s, id));
    return true;
}

void StageModel::selectNext(int offset)
{
    step(act(u"step"_s, {}, { { u"offset"_s, offset } }));
}

void StageModel::setMode(Mode mode)
{
    step(act(u"layout"_s, {}, { { u"layout"_s, mode == Grid ? u"grid"_s : u"single"_s } }));
}

void StageModel::toggleFocus()
{
    if (!m_selected.isEmpty())
        step(act(u"focus"_s, m_selected));
}

bool StageModel::move(const QString& id, const QString& target)
{
    if (id == target || !m_staged.contains(id) || !m_staged.contains(target))
        return false;
    step(act(u"move"_s, id, { { u"target"_s, target } }));
    return true;
}

void StageModel::minimize(const QString& id)
{
    if (m_staged.contains(id))
        step(act(u"dismiss"_s, id));
}

void StageModel::noteClosing(const QString& id)
{
    step(act(u"closing"_s, id));
}

void StageModel::cancelClosing(const QString& id)
{
    step(act(u"notClosing"_s, id));
}

void StageModel::togglePin(const QString& id)
{
    step(act(u"pin"_s, id, { { u"origin"_s, origin(id) } }));
}

void StageModel::arrangePins(const QStringList& ids)
{
    step(act(u"arrangePins"_s, {}, { { u"ids"_s, QJsonArray::fromStringList(ids) } }));
}

void StageModel::setGroupsUnreads(bool value)
{
    if (std::exchange(m_groupsUnreads, value) == value)
        return;
    m_settings.setValue(u"window/groupUnreads"_s, value);
    updateUnreads();
    emit groupsUnreadsChanged();
}

void StageModel::updateUnreads()
{
    QJsonObject unreads;
    if (m_groupsUnreads) {
        unreads.insert("ids"_L1, QJsonArray::fromStringList(m_sessions.unseen()));
        if (m_windows.watching() && m_sessions.visible().contains(m_selected))
            unreads.insert("viewing"_L1, m_selected);
    }
    step(act(u"unreads"_s, {}, unreads));
}

void StageModel::openCanvas(const QString& id, const QString& section)
{
    if (!select(id))
        return;
    m_canvasModel.open(id, section);
    step(act(u"canvas"_s, id, { { u"showsCanvas"_s, m_canvasModel.showsSomething(id) } }));
}

void StageModel::closeCanvas()
{
    if (!m_canvas.isEmpty())
        m_canvasModel.closeCanvas(m_canvas);
    step(act(u"hideCanvas"_s));
}

void StageModel::setCanvasWide(bool value)
{
    if (value && m_canvas.isEmpty())
        return;
    if (std::exchange(m_canvasWide, value) != value)
        emit canvasChanged();
}

QJsonObject StageModel::origin(const QString& id) const
{
    const auto* session = m_sessions.session(id);
    return { { u"owner"_s, session ? session->ownerUserId : QString {} }, { u"host"_s, session ? session->hostDeviceId : QString {} } };
}

QJsonObject StageModel::showing(const QString& id) const
{
    return act(u"show"_s, id, { { u"origin"_s, origin(id) }, { u"showsCanvas"_s, m_canvasModel.showsSomething(id) } });
}

QJsonArray StageModel::step(const QJsonObject& action)
{
    const auto taken = runtimeStep(kodosi_stage_step, m_stage, action);
    const auto next = taken["stage"_L1].toObject();
    if (next.isEmpty())
        return {};
    const auto effects = taken["effects"_L1].toArray();
    save(taken["saved"_L1].toObject());
    take(next);
    for (const auto& closed : named(effects, "canvasClosed"_L1))
        m_canvasModel.closeCanvas(closed);
    return effects;
}

void StageModel::take(const QJsonObject& next)
{
    const auto layout = next["layout"_L1].toString();
    if (m_stage.value("layout"_L1) != layout)
        m_settings.setValue(u"window/stageLayout"_s, layout == "grid"_L1 ? layout : u"focus"_s);
    m_stage = next;
    const auto staged = strings(next["staged"_L1]);
    const bool awaits = !next["waiting"_L1].toArray().isEmpty();
    const auto selected = next["selected"_L1].toString();
    const auto focused = next["focused"_L1].toString();
    const auto front = focused.isEmpty() ? selected : focused;
    const auto canvas = next["canvas"_L1].toString();
    const auto pins = strings(next["pins"_L1]);
    const auto unreads = strings(next["unreads"_L1]);
    const auto mode = layout == "grid"_L1 && focused.isEmpty() ? Grid : Focus;
    const auto before = std::exchange(m_staged, staged);
    const bool stagedMoved = before != staged;
    const bool awaitsMoved = std::exchange(m_awaits, awaits) != awaits;
    const bool selectedMoved = std::exchange(m_selected, selected) != selected;
    const bool frontMoved = std::exchange(m_front, front) != front;
    const bool canvasMoved = std::exchange(m_canvas, canvas) != canvas;
    const bool wideEnded = canvas.isEmpty() && std::exchange(m_canvasWide, false);
    const bool modeMoved = std::exchange(m_mode, mode) != mode;
    const bool pinsMoved = std::exchange(m_pins, pins) != pins;
    const bool unreadsMoved = std::exchange(m_unreads, unreads) != unreads;
    if (canvasMoved || wideEnded)
        emit canvasChanged();
    if (stagedMoved || frontMoved || modeMoved)
        emit changed();
    if (stagedMoved)
        emit stagedChanged();
    if (awaitsMoved)
        emit awaitsChanged();
    if (selectedMoved)
        emit selectedChanged();
    if (pinsMoved)
        emit pinsChanged();
    if (unreadsMoved)
        emit unreadsChanged();
    // An account takes its sessions with it.
    if (m_account.isEmpty())
        return;
    for (const auto& id : before) {
        if (!staged.contains(id))
            emit left(id);
    }
}

void StageModel::save(const QJsonObject& saved)
{
    const auto before = std::exchange(m_saved, saved);
    if (m_account.isEmpty())
        return;
    const auto keepIn = [&](const QString& group, QLatin1StringView field) {
        const auto key = group + u'/' + m_account;
        const auto value = saved[field];
        if (value == before[field])
            return;
        if (value.isNull())
            m_settings.remove(key);
        else
            m_settings.setValue(key, value.isArray() ? QVariant(strings(value)) : value.toVariant());
    };
    keepIn(u"stage"_s, "terminals"_L1);
    keepIn(u"selected"_s, "selected"_L1);
    keepIn(u"canvasOpen"_s, "canvasOpen"_L1);
    keepIn(u"origins"_s, "origins"_L1);
    keepIn(u"pins"_s, "pins"_L1);
}

void StageModel::switchAccount(const QString& userId)
{
    const auto account = userId.isEmpty() ? u"local"_s
                                          : QString::fromLatin1(userId.toUtf8().toBase64(
                                                QByteArray::Base64UrlEncoding | QByteArray::OmitTrailingEquals));
    const auto kept = [&](const QString& group) { return m_settings.value(group + u'/' + account); };
    const auto list = [&](const QString& group) { return QJsonArray::fromStringList(kept(group).toStringList()); };
    m_account.clear();
    m_listed.reset();
    step(act(u"account"_s, {},
        { { u"terminals"_s, list(u"stage"_s) }, { u"selected"_s, orNull(kept(u"selected"_s).toString()) },
            { u"canvasOpen"_s, kept(u"canvasOpen"_s).toBool() },
            { u"origins"_s, QJsonObject::fromVariantMap(kept(u"origins"_s).toMap()) }, { u"pins"_s, list(u"pins"_s) } }));
    m_account = account;
}

void StageModel::followSessions()
{
    QJsonArray listed;
    for (const auto& session : m_sessions.all()) {
        listed.append(QJsonObject { { u"id"_s, session.id }, { u"owner"_s, session.ownerUserId }, { u"host"_s, session.hostDeviceId },
            { u"local"_s, session.local() }, { u"hidden"_s, session.hidden }, { u"restoredFrom"_s, orNull(session.restoredFrom) },
            { u"showsCanvas"_s, m_canvasModel.showsSomething(session.id) } });
    }
    if (std::exchange(m_listed, listed) == listed)
        return;
    auto arrived = named(step(act(u"sessions"_s, {}, { { u"sessions"_s, listed } })), "arrived"_L1);
    arrived.removeIf([this](const QString& id) { return !m_staged.contains(id); });
    if (!arrived.isEmpty())
        emit restored(arrived);
}

}
