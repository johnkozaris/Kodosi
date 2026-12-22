#include "presentation/Workspace.hpp"
#include "presentation/CanvasModel.hpp"
#include "presentation/DesktopSettings.hpp"
#include "presentation/DesktopStateModel.hpp"
#include "presentation/SessionCatalogModel.hpp"

#include <QJsonArray>

#include <utility>

using namespace Qt::StringLiterals;

namespace kodosi {

Workspace::Workspace(CommandSink& commands, SessionCatalogModel& sessions, CanvasModel& canvas, DesktopStateModel& desktop,
    DesktopSettings& settings)
    : m_commands(commands)
    , m_sessions(sessions)
    , m_canvas(canvas)
    , m_desktop(desktop)
    , m_settings(settings)
    , m_account(commands)
    , m_people(commands)
    , m_devices(commands)
    , m_projects(commands, sessions, desktop, m_account)
    , m_sessionActions(commands, sessions, desktop, settings, m_account, m_devices, m_projects)
    , m_dosi(commands, sessions, canvas, desktop, m_projects, m_sessionActions)
    , m_sharing(commands, desktop)
{
    connect(&commands, &CommandSink::accountChanged, this, &Workspace::forgetAccount);
    connect(&commands, &CommandSink::failed, this, &Workspace::setError);
    // The next thing that the person does takes the last problem away.
    connect(&m_projects, &ProjectsModel::asked, this, &Workspace::clearError);
    connect(&m_sessionActions, &SessionActionsModel::asked, this, &Workspace::clearError);
    // Only a device that may use the account reads its projects.
    connect(&m_devices, &DevicesModel::changed, this, [this] {
        if (!m_devices.localDeviceEnrolled() && !m_projects.selectedProjectId().isEmpty())
            m_projects.open({});
    });

    commands.hear("system.ready"_L1, this, [this](const QJsonObject& event) { welcome(event); });
    commands.hear("system.updateRequired"_L1, this,
        [this](const QJsonObject&) { setError(tr("This version of Kodosi is too old for the server. Update Kodosi.")); });
    commands.hear("session.notice"_L1, this, [this](const QJsonObject& event) { setError(event["message"_L1].toString()); });
    commands.hear("auth.restoring"_L1, this, [this](const QJsonObject& event) {
        m_account.restore(event);
        restoreSessions();
    });
    commands.hear("auth.ready"_L1, this, [this](const QJsonObject& event) { settle(event); });
    commands.hear("auth.required"_L1, this, [this](const QJsonObject& event) { settle(event); });

    connect(&sessions, &SessionCatalogModel::visibleChanged, this, &Workspace::reportVisible);
    connect(&desktop, &DesktopStateModel::watchingChanged, this, &Workspace::reportVisible);
    connect(&desktop, &DesktopStateModel::onScreenChanged, this, &Workspace::reportVisible);

    connect(&m_dosi, &DosiModel::canvasChanged, this, &Workspace::viewDosiCanvas);
    for (const auto signal : { &DesktopStateModel::dosiOpenChanged, &DesktopStateModel::sidebarOpenChanged,
             &DesktopStateModel::onScreenChanged })
        connect(&desktop, signal, this, &Workspace::viewDosiCanvas);

    // One act changes several of these. The canvas follows the place where it ends.
    connect(&sessions, &SessionCatalogModel::authoritativeSnapshotApplied, this, &Workspace::followCanvas, Qt::QueuedConnection);
    connect(&sessions, &SessionCatalogModel::visibleChanged, this, &Workspace::followCanvas, Qt::QueuedConnection);
    connect(&desktop, &DesktopStateModel::activeViewChanged, this, &Workspace::followCanvas, Qt::QueuedConnection);
    connect(&desktop, &DesktopStateModel::stageChanged, this, &Workspace::followCanvas, Qt::QueuedConnection);
    connect(&m_projects, &ProjectsModel::selectionChanged, this, &Workspace::followCanvas, Qt::QueuedConnection);
    connect(&m_projects, &ProjectsModel::presentationChanged, this, &Workspace::followCanvas, Qt::QueuedConnection);
    connect(&m_dosi, &DosiModel::canvasChanged, this, &Workspace::followDosiCanvas, Qt::QueuedConnection);
    connect(&desktop, &DesktopStateModel::dosiTakesKeysChanged, this, &Workspace::followDosiCanvas, Qt::QueuedConnection);
}

void Workspace::setError(const QString& error)
{
    if (error.isEmpty() && m_error.isEmpty())
        return;
    m_error = error;
    emit errorChanged();
}

void Workspace::forgetAccount(const CommandSink::Account& before)
{
    const auto now = m_commands.account();
    if (now == CommandSink::Account {})
        m_told.reset();
    m_viewedDosiCanvas.clear();
    m_people.reset();
    m_devices.reset();
    m_projects.reset();
    m_dosi.reset();
    m_sharing.reset();
    // A link that came before anyone signed in waits for the sign-in.
    m_sessionActions.reset(!before.userId.isEmpty());
    m_account.reset();
    m_desktop.switchAccount(now.userId);
    m_sessions.reset();
    if (!now.userId.isEmpty())
        clearError();
}

void Workspace::welcome(const QJsonObject& event)
{
    m_commands.forget(this, "session.restore"_L1);
    m_told.emplace();
    m_sharing.reset();
    reportLook();
    reportVisible();
    emit hostReady(event["awaySeconds"_L1].toInt());
}

void Workspace::settle(const QJsonObject& event)
{
    m_account.settle(event);
    m_devices.setEnrolled(m_account.signedIn() && event["enrolled"_L1].toBool(true));
    const auto reason = event["reason"_L1].toString();
    if (reason == "expired"_L1)
        setError(tr("Your sign-in has ended. Sign in again."));
    else if (reason == "accountDeleted"_L1)
        setError(tr("Your Kodosi account is deleted."));
    else if (reason == "accountBanned"_L1)
        setError(tr("This account is banned because it tried too many user names. Ask the operator of this Kodosi server to remove the ban."));
    restoreSessions();
    refresh();
    m_sessionActions.activatePendingLink();
}

void Workspace::refresh()
{
    m_sessions.refresh();
    if (!m_account.signedIn())
        return;
    m_commands.perform("friends.refresh"_L1);
    m_commands.perform("devices.refresh"_L1);
    m_commands.perform("project.list"_L1);
    if (const auto selected = m_projects.selectedProjectId(); !selected.isEmpty())
        m_projects.open(selected);
}

void Workspace::restoreSessions()
{
    if (!m_told || m_told->restored || m_commands.asks(this, "session.restore"_L1))
        return;
    m_commands.ask("session.restore"_L1, {}, this, [this](const CommandSink::Answer& answer) {
        if (!answer)
            m_commands.report(answer.error());
        else if (m_told)
            m_told->restored = true;
    });
}

void Workspace::reportVisible()
{
    const auto visible = std::tuple { m_sessions.visible(), m_desktop.watching(), m_desktop.onScreen() };
    if (!m_told || m_told->visible == visible)
        return;
    const auto& [sessionIds, watching, onScreen] = visible;
    if (m_commands.perform("session.visible"_L1,
            { { u"sessionIds"_s, QJsonArray::fromStringList(sessionIds) }, { u"watching"_s, watching }, { u"onScreen"_s, onScreen } }))
        m_told->visible = visible;
}

void Workspace::setTerminalLook(const QString& look)
{
    m_terminalLook = look;
    reportLook();
}

void Workspace::reportLook()
{
    if (m_told && !m_terminalLook.isEmpty() && m_told->look != m_terminalLook
        && m_commands.perform("app.look"_L1, { { u"look"_s, m_terminalLook } }))
        m_told->look = m_terminalLook;
}

QString Workspace::frontSessionId() const
{
    const auto staged = m_desktop.stagedSessionIds();
    QString front;
    if (m_desktop.activeView() == DesktopStateModel::Sessions) {
        front = m_desktop.selectedSessionId();
        if (!staged.contains(front) && m_desktop.stageLayoutMode() == DesktopStateModel::Grid && staged.size() == 1)
            front = staged.first();
    } else if (m_desktop.activeView() == DesktopStateModel::Projects) {
        const auto view = m_projects.presentation();
        const auto shown = view.value(u"terminal"_s).toString();
        if (view.value(u"section"_s).toInt() == 0 && m_projects.sessionIds().contains(shown))
            front = shown;
    }
    return staged.contains(front) && m_sessions.visible().contains(front) ? front : QString {};
}

bool Workspace::shownInProject(const QString& sessionId) const
{
    return m_desktop.activeView() == DesktopStateModel::Projects && m_projects.presentation().value(u"terminal"_s) == sessionId;
}

void Workspace::openCanvas(const QString& sessionId, const QString& section)
{
    if (shownInProject(sessionId)) {
        m_canvas.open(sessionId, section);
        m_projects.setPresentation(u"showsCanvas"_s, true);
    } else {
        m_desktop.openCanvas(sessionId, section);
    }
}

void Workspace::closeCanvas(const QString& sessionId)
{
    if (shownInProject(sessionId)) {
        m_canvas.closeCanvas(sessionId);
        m_projects.setPresentation(u"showsCanvas"_s, false);
        m_projects.setPresentation(u"canvasWide"_s, false);
    } else {
        m_desktop.closeCanvas();
    }
}

bool Workspace::canvasOpen(const QString& sessionId) const
{
    if (m_desktop.activeView() == DesktopStateModel::Projects)
        return shownInProject(sessionId) && m_projects.presentation().value(u"showsCanvas"_s).toBool();
    return m_desktop.canvasSessionId() == sessionId;
}

void Workspace::followCanvas()
{
    const auto id = frontSessionId();
    if (!id.isEmpty() && m_canvas.follow(id, canvasOpen(id), m_settings.opensCanvas()))
        openCanvas(id, {});
}

void Workspace::viewDosiCanvas()
{
    const auto canvas = m_dosi.canvas();
    const bool shown = m_desktop.dosiOpen() && m_desktop.sidebarOpen() && m_desktop.onScreen();
    const auto id = shown && canvas.value(u"kind"_s) == u"remote"_s ? canvas.value(u"id"_s).toString() : QString {};
    if (id == m_viewedDosiCanvas)
        return;
    if (const auto old = std::exchange(m_viewedDosiCanvas, id); !old.isEmpty()) {
        m_sessions.setVisible(old, false);
        m_sessionActions.release(old);
    }
    if (!id.isEmpty()) {
        m_sessions.setVisible(id, true);
        m_sessionActions.openRemote(id, true);
    }
}

void Workspace::followDosiCanvas()
{
    const auto id = m_dosi.canvas().value(u"id"_s).toString();
    if (id.isEmpty() || !m_desktop.dosiOpen() || !m_desktop.sidebarOpen() || !m_desktop.onScreen())
        return;
    if (m_canvas.follow(id, m_desktop.dosiCanvasShown(), m_settings.opensCanvas() && m_desktop.dosiTakesKeys()))
        m_desktop.setDosiCanvasShown(true);
}

void Workspace::addFiles(const QString& sessionId, const QList<QUrl>& files)
{
    bool sending = false;
    for (const auto& file : files)
        sending = m_canvas.attach(sessionId, file) || sending;
    if (!sending)
        return;
    if (const auto* session = m_sessions.session(sessionId); session && session->dosi)
        m_canvas.show(sessionId, u"files"_s);
    else
        openCanvas(sessionId, u"files"_s);
}
}
