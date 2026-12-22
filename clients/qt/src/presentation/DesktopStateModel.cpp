#include "presentation/DesktopStateModel.hpp"
#include "app/AppActivation.hpp"
#include "presentation/CanvasModel.hpp"
#include "presentation/SessionCatalogModel.hpp"
#include "runtime/RuntimeCall.hpp"

#include <QEvent>
#include <QGuiApplication>
#include <QWindow>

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

DesktopStateModel::DesktopStateModel(std::unique_ptr<QSettings> settings, SessionCatalogModel& sessions, CanvasModel& canvas)
    : m_settings(std::move(settings))
    , m_sessions(sessions)
    , m_canvasModel(canvas)
    , m_place(*m_settings, u"window"_s)
    , m_notesPlace(*m_settings, u"notesWindow"_s)
    , m_notesOnTop(m_settings->value(u"notesWindow/onTop"_s, false).toBool())
    , m_mode(m_settings->value(u"window/stageLayout"_s, u"focus"_s).toString() == "grid"_L1 ? Grid : Focus)
    , m_sidebarOpen(m_settings->value(u"window/sidebar"_s, true).toBool())
    , m_projectsCollapsed(m_settings->value(u"window/projectsCollapsed"_s, false).toBool())
    , m_groupUnreads(m_settings->value(u"window/groupUnreads"_s, false).toBool())
    , m_listWidth(std::clamp(m_settings->value(u"window/sidebarWidth"_s, 252.0).toDouble(), 220.0, 380.0))
    , m_dosiWidth(std::clamp(m_settings->value(u"window/dosiWidth"_s, 420.0).toDouble(), 340.0, 640.0))
    , m_dosiOpen(m_settings->value(u"window/dosi"_s, false).toBool())
{
    m_stage.insert("layout"_L1, m_mode == Grid ? u"grid"_s : u"single"_s);
    for (const auto* place : { &m_place, &m_notesPlace })
        connect(place, &WindowPlace::notSaved, this, [this] { fail(tr("Kodosi could not save the window preferences.")); });
    connect(&sessions, &SessionCatalogModel::authoritativeSnapshotApplied, this, &DesktopStateModel::reconcile);
    connect(&sessions, &SessionCatalogModel::attentionChanged, this, [this] {
        if (m_groupUnreads)
            updateUnreads();
    });
}

DesktopStateModel::~DesktopStateModel()
{
    m_place.save();
    m_notesPlace.save();
}

bool DesktopStateModel::keep(bool& held, bool value, const QString& key)
{
    if (std::exchange(held, value) == value)
        return false;
    m_settings->setValue(key, value);
    return true;
}

void DesktopStateModel::setActiveView(ActiveView value)
{
    if (m_activeView == value)
        return;
    if (m_activeView == Sessions || m_activeView == Projects)
        m_workView = m_activeView;
    m_activeView = value;
    setDosiCanvasShown(false);
    emit activeViewChanged();
}

void DesktopStateModel::togglePage(ActiveView page)
{
    if (m_activeView == page)
        leavePage();
    else
        setActiveView(page);
}

void DesktopStateModel::leavePage()
{
    if (m_activeView == Settings || m_activeView == People)
        setActiveView(m_workView);
}

void DesktopStateModel::showSettings(SettingsSection section, bool focusesDeviceCode)
{
    if (std::exchange(m_settingsSection, section) != section)
        emit settingsSectionChanged();
    if (std::exchange(m_focusesDeviceCode, focusesDeviceCode) != focusesDeviceCode)
        emit focusesDeviceCodeChanged();
    setActiveView(Settings);
}

void DesktopStateModel::setSidebarOpen(bool value)
{
    if (!keep(m_sidebarOpen, value, u"window/sidebar"_s))
        return;
    emit sidebarOpenChanged();
    emit sidebarWidthChanged();
}

qreal DesktopStateModel::sidebarWidth() const
{
    return !m_sidebarOpen ? 78 : m_dosiOpen ? m_dosiWidth : m_listWidth;
}

void DesktopStateModel::resizeSidebar(qreal width)
{
    if (!m_sidebarOpen)
        return;
    auto& held = m_dosiOpen ? m_dosiWidth : m_listWidth;
    const auto next = m_dosiOpen ? std::clamp(width, 340.0, 640.0) : std::clamp(width, 220.0, 380.0);
    if (qFuzzyCompare(held, next))
        return;
    held = next;
    m_settings->setValue(m_dosiOpen ? u"window/dosiWidth"_s : u"window/sidebarWidth"_s, next);
    emit sidebarWidthChanged();
}

void DesktopStateModel::setProjectsCollapsed(bool value)
{
    if (keep(m_projectsCollapsed, value, u"window/projectsCollapsed"_s))
        emit projectsCollapsedChanged();
}

void DesktopStateModel::setGroupUnreads(bool value)
{
    if (!keep(m_groupUnreads, value, u"window/groupUnreads"_s))
        return;
    updateUnreads();
    emit groupUnreadsChanged();
}

void DesktopStateModel::updateUnreads()
{
    QJsonObject unreads;
    if (m_groupUnreads) {
        unreads.insert("ids"_L1, QJsonArray::fromStringList(m_sessions.unseen()));
        if (watching() && m_sessions.visible().contains(m_selected))
            unreads.insert("viewing"_L1, m_selected);
    }
    step(act(u"unreads"_s, {}, unreads));
}

void DesktopStateModel::setDosiOpen(bool value)
{
    if (!keep(m_dosiOpen, value, u"window/dosi"_s))
        return;
    if (!value)
        setDosiCanvasShown(false);
    emit dosiOpenChanged();
    emit sidebarWidthChanged();
}

void DesktopStateModel::setDosiCanvasShown(bool value)
{
    if (std::exchange(m_dosiCanvasShown, value) != value)
        emit dosiCanvasChanged();
}

void DesktopStateModel::setDosiCanvasComputer(const QString& value)
{
    if (std::exchange(m_dosiCanvasComputer, value) != value)
        emit dosiCanvasChanged();
}

void DesktopStateModel::setDosiOn(bool value)
{
    if (std::exchange(m_dosiOn, value) == value)
        return;
    if (!value)
        setDosiOpen(false);
    emit dosiOnChanged();
}

void DesktopStateModel::openDosi()
{
    if (!m_dosiOn)
        return;
    setSidebarOpen(true);
    setDosiOpen(true);
}

void DesktopStateModel::toggleDosi()
{
    if (m_dosiOpen && m_sidebarOpen)
        setDosiOpen(false);
    else
        openDosi();
}

bool DesktopStateModel::stageSession(const QString& id, bool revealStage)
{
    const auto* session = m_sessions.session(id);
    if (!session || !session->canOpen())
        return false;
    const auto effects = step(showing(id));
    if (!m_staged.contains(id)) {
        if (holds(effects, "full"_L1))
            fail(tr("Six sessions are open. Minimize one to open another."));
        return false;
    }
    for (const auto& leaving : named(effects, "madeRoom"_L1))
        emit madeRoom(leaving);
    if (revealStage)
        setActiveView(Sessions);
    clearError();
    return true;
}

bool DesktopStateModel::hasRoom(const QString& id) const
{
    return !holds(runtimeStep(kodosi_stage_step, m_stage, showing(id))["effects"_L1].toArray(), "full"_L1);
}

bool DesktopStateModel::roomFor(const QString& id)
{
    if (hasRoom(id))
        return true;
    fail(tr("Six sessions are open. Minimize one to open another."));
    return false;
}

bool DesktopStateModel::selectSession(const QString& id)
{
    if (!m_staged.contains(id))
        return stageSession(id, false);
    step(act(u"select"_s, id));
    clearError();
    return true;
}

void DesktopStateModel::selectAdjacentSession(int offset)
{
    step(act(u"step"_s, {}, { { u"offset"_s, offset } }));
    clearError();
}

void DesktopStateModel::setStageLayoutMode(StageLayoutMode mode)
{
    step(act(u"layout"_s, {}, { { u"layout"_s, mode == Grid ? u"grid"_s : u"single"_s } }));
}

void DesktopStateModel::toggleFocusForSelectedSession()
{
    if (!m_selected.isEmpty())
        step(act(u"focus"_s, m_selected));
}

bool DesktopStateModel::moveStaged(const QString& id, const QString& target)
{
    if (id == target || !m_staged.contains(id) || !m_staged.contains(target))
        return false;
    step(act(u"move"_s, id, { { u"target"_s, target } }));
    return true;
}

bool DesktopStateModel::unstageSession(const QString& id)
{
    if (!m_staged.contains(id))
        return false;
    step(act(u"dismiss"_s, id));
    return true;
}

void DesktopStateModel::keepShown()
{
    if (!m_kept)
        step(act(u"keepShown"_s));
}

void DesktopStateModel::noteClosing(const QString& id)
{
    step(act(u"closing"_s, id));
}

void DesktopStateModel::cancelClosing(const QString& id)
{
    step(act(u"notClosing"_s, id));
}

void DesktopStateModel::togglePin(const QString& id)
{
    step(act(u"pin"_s, id, { { u"origin"_s, origin(id) } }));
}

void DesktopStateModel::arrangePins(const QStringList& ids)
{
    step(act(u"arrangePins"_s, {}, { { u"ids"_s, QJsonArray::fromStringList(ids) } }));
}

void DesktopStateModel::arrangeFolders(const QStringList& keys)
{
    step(act(u"arrangeFolders"_s, {}, { { u"keys"_s, QJsonArray::fromStringList(keys) } }));
}

void DesktopStateModel::openCanvas(const QString& id, const QString& section)
{
    if (!selectSession(id))
        return;
    m_canvasModel.open(id, section);
    step(act(u"canvas"_s, id, { { u"showsCanvas"_s, m_canvasModel.showsSomething(id) } }));
}

void DesktopStateModel::closeCanvas()
{
    if (!m_canvas.isEmpty())
        m_canvasModel.closeCanvas(m_canvas);
    step(act(u"hideCanvas"_s));
}

void DesktopStateModel::setCanvasWide(bool value)
{
    if (value && m_canvas.isEmpty())
        return;
    if (std::exchange(m_canvasWide, value) != value)
        emit canvasChanged();
}

QJsonObject DesktopStateModel::origin(const QString& id) const
{
    const auto* session = m_sessions.session(id);
    return { { u"owner"_s, session ? session->ownerUserId : QString {} }, { u"host"_s, session ? session->hostDeviceId : QString {} } };
}

QJsonObject DesktopStateModel::showing(const QString& id) const
{
    return act(u"show"_s, id, { { u"origin"_s, origin(id) }, { u"showsCanvas"_s, m_canvasModel.showsSomething(id) } });
}

QJsonArray DesktopStateModel::step(const QJsonObject& action)
{
    const auto taken = runtimeStep(kodosi_stage_step, m_stage, action);
    const auto next = taken["stage"_L1].toObject();
    if (next.isEmpty())
        return {};
    m_kept = action["type"_L1] == "keepShown"_L1;
    const auto effects = taken["effects"_L1].toArray();
    save(taken["saved"_L1].toObject());
    show(next);
    for (const auto& closed : named(effects, "canvasClosed"_L1))
        m_canvasModel.closeCanvas(closed);
    return effects;
}

void DesktopStateModel::show(const QJsonObject& next)
{
    const auto layout = next["layout"_L1].toString();
    if (m_stage.value("layout"_L1) != layout)
        m_settings->setValue(u"window/stageLayout"_s, layout == "grid"_L1 ? layout : u"focus"_s);
    m_stage = next;
    const auto staged = strings(next["staged"_L1]);
    const auto selected = next["selected"_L1].toString();
    const auto canvas = next["canvas"_L1].toString();
    const auto pins = strings(next["pins"_L1]);
    const auto unreads = strings(next["unreads"_L1]);
    const auto mode = layout == "grid"_L1 && next["focused"_L1].isNull() ? Grid : Focus;
    const bool stagedChanged = std::exchange(m_staged, staged) != staged;
    const bool selectedChanged = std::exchange(m_selected, selected) != selected;
    const bool canvasMoved = std::exchange(m_canvas, canvas) != canvas;
    const bool wideEnded = canvas.isEmpty() && std::exchange(m_canvasWide, false);
    const bool modeChanged = std::exchange(m_mode, mode) != mode;
    const bool pinsChanged = std::exchange(m_pins, pins) != pins;
    const bool unreadsChanged = std::exchange(m_unreadSection, unreads) != unreads;
    m_sessions.setFolderOrder(strings(next["folderOrder"_L1]));
    if (canvasMoved || wideEnded)
        emit canvasChanged();
    if (stagedChanged || selectedChanged || modeChanged)
        emit stageChanged();
    if (stagedChanged)
        emit stagedSessionIdsChanged();
    if (selectedChanged)
        emit selectedSessionIdChanged();
    if (pinsChanged)
        emit pinnedSessionIdsChanged();
    if (unreadsChanged)
        emit unreadSectionChanged();
}

void DesktopStateModel::save(const QJsonObject& saved)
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
            m_settings->remove(key);
        else
            m_settings->setValue(key, value.isArray() ? QVariant(strings(value)) : value.toVariant());
    };
    keepIn(u"stage"_s, "terminals"_L1);
    keepIn(u"selected"_s, "selected"_L1);
    keepIn(u"canvasOpen"_s, "canvasOpen"_L1);
    keepIn(u"origins"_s, "origins"_L1);
    keepIn(u"pins"_s, "pins"_L1);
    keepIn(u"folders"_s, "folderOrder"_L1);
}

void DesktopStateModel::switchAccount(const QString& userId)
{
    const auto account = userId.isEmpty() ? u"local"_s
                                          : QString::fromLatin1(userId.toUtf8().toBase64(
                                                QByteArray::Base64UrlEncoding | QByteArray::OmitTrailingEquals));
    const auto kept = [&](const QString& group) { return m_settings->value(group + u'/' + account); };
    const auto list = [&](const QString& group) { return QJsonArray::fromStringList(kept(group).toStringList()); };
    const auto selected = kept(u"selected"_s).toString();
    m_account.clear();
    step(act(u"account"_s, {},
        { { u"terminals"_s, list(u"stage"_s) }, { u"selected"_s, selected.isEmpty() ? QJsonValue() : QJsonValue(selected) },
            { u"canvasOpen"_s, kept(u"canvasOpen"_s).toBool() },
            { u"origins"_s, QJsonObject::fromVariantMap(kept(u"origins"_s).toMap()) }, { u"pins"_s, list(u"pins"_s) },
            { u"folderOrder"_s, list(u"folders"_s) } }));
    m_account = account;
    m_notedOutside.clear();
    emit notedOutsideChanged();
    m_dismissedNotes.clear();
    emit dismissedNotesChanged();
}

void DesktopStateModel::reconcile()
{
    QJsonArray listed;
    for (const auto& session : m_sessions.all()) {
        listed.append(QJsonObject { { u"id"_s, session.id }, { u"owner"_s, session.ownerUserId }, { u"host"_s, session.hostDeviceId },
            { u"local"_s, session.local() }, { u"hidden"_s, session.hidden },
            { u"restoredFrom"_s, session.restoredFrom.isEmpty() ? QJsonValue() : QJsonValue(session.restoredFrom) },
            { u"showsCanvas"_s, m_canvasModel.showsSomething(session.id) } });
    }
    auto arrived = named(step(act(u"sessions"_s, {}, { { u"sessions"_s, listed } })), "arrived"_L1);
    if (m_notedOutside.removeIf([this](const QString& id) { return !m_sessions.session(id); }) > 0)
        emit notedOutsideChanged();
    if (m_dismissedNotes.removeIf([this](QVariantMap::iterator note) { return !m_sessions.session(note.key()); }) > 0)
        emit dismissedNotesChanged();
    arrived.removeIf([this](const QString& id) { return !m_staged.contains(id); });
    if (!arrived.isEmpty())
        emit restored(arrived);
}

void DesktopStateModel::setModalVisible(QObject* modal, bool visible)
{
    if (!modal)
        return;
    const bool wasOpen = modalOpen();
    if (visible && !m_modals.contains(modal))
        m_modals.insert(modal, connect(modal, &QObject::destroyed, this, [this, modal] { setModalVisible(modal, false); }));
    else if (!visible)
        disconnect(m_modals.take(modal));
    if (wasOpen != modalOpen())
        emit modalOpenChanged();
}

void DesktopStateModel::dismissDialogs()
{
    if (modalOpen())
        emit dialogsDismissed();
}

void DesktopStateModel::fail(const QString& error)
{
    m_error = error;
    emit lastErrorChanged();
}

void DesktopStateModel::clearError()
{
    if (!m_error.isEmpty())
        fail({});
}

void DesktopStateModel::noteOutside(const QString& id)
{
    if (m_notedOutside.contains(id))
        return;
    m_notedOutside.append(id);
    emit notedOutsideChanged();
}

void DesktopStateModel::dismissNote(const QString& id, const QString& note)
{
    if (std::exchange(m_dismissedNotes[id], note) != note)
        emit dismissedNotesChanged();
}

QWindow* DesktopStateModel::window() const
{
    return m_window;
}

void DesktopStateModel::attachWindow(QWindow* window, std::optional<QSize> overrideSize)
{
    m_window = window;
    m_place.attach(window, { .size = QSize(1280, 820), .smallest = QSize(820, 560), .inset = 40 }, overrideSize);
    connect(window, &QWindow::activeChanged, this, &DesktopStateModel::watchingChanged);
    connect(window, &QWindow::visibilityChanged, this, &DesktopStateModel::onScreenChanged);
    window->installEventFilter(this);
    emit watchingChanged();
    emit onScreenChanged();
}

void DesktopStateModel::attachNotesWindow(QWindow* window)
{
    m_notesWindow = window;
    m_notesPlace.attach(window, { .size = QSize(780, 720), .smallest = QSize(360, 420), .inset = 80 });
}

void DesktopStateModel::setNotesOnTop(bool value)
{
    if (keep(m_notesOnTop, value, u"notesWindow/onTop"_s))
        emit notesOnTopChanged();
}

bool DesktopStateModel::watching() const
{
    return m_window && m_window->isActive();
}

bool DesktopStateModel::onScreen() const
{
    return m_window && m_window->visibility() != QWindow::Hidden && m_window->visibility() != QWindow::Minimized;
}

void DesktopStateModel::bringToFront(const QString& activationToken)
{
    if (!m_window)
        return;
    if (m_window->windowStates() & Qt::WindowMinimized)
        m_window->setWindowStates(m_window->windowStates() & ~Qt::WindowMinimized);
    m_window->setVisible(true);
    withActivationToken(activationToken, [this] {
        m_window->raise();
        m_window->requestActivate();
    });
}

void DesktopStateModel::askForAttention()
{
    if (!m_window)
        return;
    m_window->setVisible(true);
    m_window->alert(0);
}

void DesktopStateModel::answerShowRequest()
{
    const bool inNotes = m_notesWindow && m_notesWindow->isActive();
    if (QGuiApplication::applicationState() == Qt::ApplicationActive && !inNotes)
        bringToFront();
    else
        askForAttention();
}

bool DesktopStateModel::eventFilter(QObject* object, QEvent* event)
{
    if (object == m_window && event->type() == QEvent::KeyPress)
        keepShown();
    return QObject::eventFilter(object, event);
}
}
