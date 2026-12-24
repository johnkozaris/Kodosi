#include "presentation/Workspace.hpp"
#include "presentation/AppWindows.hpp"
#include "presentation/canvas/CanvasModel.hpp"
#include "presentation/settings/DesktopSettings.hpp"
#include "presentation/sessions/SessionCatalogModel.hpp"
#include "presentation/sessions/StageModel.hpp"
#include "presentation/WorkbenchModel.hpp"

#include <QJsonArray>

#include <utility>

using namespace Qt::StringLiterals;

namespace kodosi {

Workspace::Workspace(CommandSink& commands, SessionCatalogModel& sessions, CanvasModel& canvas, StageModel& stage,
    WorkbenchModel& workbench, AppWindows& windows, DesktopSettings& settings)
    : m_commands(commands)
    , m_sessions(sessions)
    , m_canvas(canvas)
    , m_stage(stage)
    , m_workbench(workbench)
    , m_windows(windows)
    , m_settings(settings)
    , m_account(commands)
    , m_people(commands)
    , m_devices(commands, m_account)
    , m_projects(commands, sessions, workbench, windows, m_account)
    , m_opener(commands, sessions, stage, workbench, windows, m_projects)
    , m_sessionActions(commands, sessions, stage, settings, m_account, m_devices, m_opener)
    , m_dosi(commands, sessions, canvas, stage, workbench, m_projects, m_opener)
    , m_sharing(commands, windows)
{
    connect(&commands, &CommandSink::accountChanged, this, &Workspace::forgetAccount);
    connect(&commands, &CommandSink::failed, this, &Workspace::setError);
    connect(&stage, &StageModel::failed, this, &Workspace::setError);
    // The next thing that the person does takes the last problem away.
    connect(&workbench, &WorkbenchModel::pageChanged, this, &Workspace::clearError);
    connect(&stage, &StageModel::selectedChanged, this, &Workspace::clearError);
    connect(&m_projects, &ProjectsModel::asked, this, &Workspace::clearError);
    connect(&m_opener, &SessionOpener::asked, this, &Workspace::clearError);
    connect(&m_sessionActions, &SessionActionsModel::asked, this, &Workspace::clearError);
    // Only a device that may use the account reads its projects.
    connect(&m_account, &AccountModel::changed, this, [this] {
        if (!m_account.ready() && !m_projects.selectedProjectId().isEmpty())
            m_projects.open({});
        // A new host can say the same step as the one before it, so every word about the sign-in is the moment to ask.
        const auto step = m_account.step();
        if (step == "ready"_L1 || step == "signedOut"_L1 || step == "restoring"_L1)
            restoreSessions();
    });
    connect(&m_account, &AccountModel::stepChanged, this, &Workspace::followSignIn);

    commands.hear("system.ready"_L1, this, [this](const QJsonObject& event) { welcome(event); });
    commands.hear("system.updateRequired"_L1, this,
        [this](const QJsonObject&) { setError(tr("This version of Kodosi is too old for the server. Update Kodosi.")); });
    commands.hear("session.notice"_L1, this, [this](const QJsonObject& event) { setError(event["message"_L1].toString()); });

    // What the host knows of the window.
    const auto reports = [this](const auto& sender, auto... changed) { (connect(&sender, changed, this, &Workspace::reportScreen), ...); };
    reports(sessions, &SessionCatalogModel::visibleChanged);
    reports(windows, &AppWindows::watchingChanged, &AppWindows::onScreenChanged);
    reports(workbench, &WorkbenchModel::dosiOpenChanged, &WorkbenchModel::sidebarOpenChanged);
    reports(m_projects, &ProjectsModel::readingChanged);

    // One act changes several of these. The canvas follows the place where it ends.
    const auto moves = [this](const auto& sender, auto... changed) {
        (connect(&sender, changed, this, &Workspace::followCanvas, Qt::QueuedConnection), ...);
    };
    moves(sessions, &SessionCatalogModel::received, &SessionCatalogModel::visibleChanged);
    moves(stage, &StageModel::changed);
    moves(workbench, &WorkbenchModel::pageChanged);
    moves(m_projects, &ProjectsModel::selectionChanged, &ProjectsModel::presentationChanged);

    connect(&m_dosi, &DosiModel::canvasChanged, this, &Workspace::viewDosiCanvas);
    connect(&windows, &AppWindows::onScreenChanged, this, &Workspace::viewDosiCanvas);
    connect(&workbench, &WorkbenchModel::dosiOpenChanged, this, &Workspace::viewDosiCanvas);
    connect(&workbench, &WorkbenchModel::sidebarOpenChanged, this, &Workspace::viewDosiCanvas);
    connect(&m_dosi, &DosiModel::canvasChanged, this, &Workspace::followDosiCanvas, Qt::QueuedConnection);
    connect(&workbench, &WorkbenchModel::dosiTakesKeysChanged, this, &Workspace::followDosiCanvas, Qt::QueuedConnection);
}

void Workspace::setError(const QString& error)
{
    if (error.isEmpty() && m_error.isEmpty())
        return;
    m_error = error;
    emit errorChanged();
}

void Workspace::forgetAccount()
{
    const auto now = m_commands.account();
    if (now == CommandSink::Account {}) {
        m_told.reset();
        m_account.forget();
    }
    m_viewedDosiCanvas.clear();
    m_people.reset();
    m_devices.reset();
    m_projects.reset();
    m_dosi.reset();
    m_sharing.reset();
    m_opener.reset();
    m_sessionActions.reset();
    m_workbench.reset();
    m_stage.switchAccount(now.userId);
    m_sessions.reset();
    if (m_told)
        m_sessionActions.draft()->open();
    if (!now.userId.isEmpty())
        clearError();
}

void Workspace::welcome(const QJsonObject& event)
{
    m_commands.forget(this, "session.restore"_L1);
    m_told.emplace();
    m_sharing.reset();
    m_sessionActions.draft()->open();
    reportLook();
    reportScreen();
    emit hostReady(event["awaySeconds"_L1].toInt());
}

void Workspace::followSignIn(const QString& before)
{
    const auto step = m_account.step();
    if (!before.isEmpty() && step == "signedOut"_L1 && !m_account.message().isEmpty())
        setError(m_account.message());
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

void Workspace::reportScreen()
{
    const bool onScreen = m_windows.onScreen();
    const Visible visible { .sessionIds = m_sessions.visible(), .dosi = m_workbench.showsDosi() && onScreen, .project = m_projects.readingId(),
        .watching = m_windows.watching(), .onScreen = onScreen };
    if (!m_told || m_told->visible == visible)
        return;
    QJsonObject shows { { u"sessionIds"_s, QJsonArray::fromStringList(visible.sessionIds) }, { u"dosi"_s, visible.dosi },
        { u"watching"_s, visible.watching }, { u"onScreen"_s, visible.onScreen } };
    if (!visible.project.isEmpty())
        shows.insert("projectId"_L1, visible.project);
    if (m_commands.perform("app.shows"_L1, shows))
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
    const auto staged = m_stage.staged();
    QString front;
    if (m_workbench.page() == WorkbenchModel::Sessions) {
        front = m_stage.selected();
        if (!staged.contains(front) && m_stage.mode() == StageModel::Grid && staged.size() == 1)
            front = staged.first();
    } else if (m_workbench.page() == WorkbenchModel::Projects) {
        const auto view = m_projects.presentation();
        const auto shown = view.value(u"terminal"_s).toString();
        if (view.value(u"section"_s).toInt() == 0 && m_projects.sessionIds().contains(shown))
            front = shown;
    }
    return staged.contains(front) && m_sessions.visible().contains(front) ? front : QString {};
}

bool Workspace::shownInProject(const QString& sessionId) const
{
    return m_workbench.page() == WorkbenchModel::Projects && m_projects.presentation().value(u"terminal"_s) == sessionId;
}

void Workspace::openCanvas(const QString& sessionId, const QString& section)
{
    if (shownInProject(sessionId)) {
        m_canvas.open(sessionId, section);
        m_projects.setPresentation(u"showsCanvas"_s, true);
    } else {
        m_stage.openCanvas(sessionId, section);
    }
}

void Workspace::closeCanvas(const QString& sessionId)
{
    if (shownInProject(sessionId)) {
        m_canvas.closeCanvas(sessionId);
        m_projects.setPresentation(u"showsCanvas"_s, false);
        m_projects.setPresentation(u"canvasWide"_s, false);
    } else {
        m_stage.closeCanvas();
    }
}

bool Workspace::canvasOpen(const QString& sessionId) const
{
    if (m_workbench.page() == WorkbenchModel::Projects)
        return shownInProject(sessionId) && m_projects.presentation().value(u"showsCanvas"_s).toBool();
    return m_stage.canvas() == sessionId;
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
    const bool shown = m_workbench.showsDosi() && m_windows.onScreen();
    const auto id = shown && canvas.value(u"kind"_s) == u"remote"_s ? canvas.value(u"id"_s).toString() : QString {};
    if (id == m_viewedDosiCanvas)
        return;
    if (const auto old = std::exchange(m_viewedDosiCanvas, id); !old.isEmpty()) {
        m_sessions.setVisible(old, false);
        m_opener.release(old);
    }
    if (!id.isEmpty()) {
        m_sessions.setVisible(id, true);
        m_opener.connectRemote(id);
    }
}

void Workspace::followDosiCanvas()
{
    const auto id = m_dosi.canvas().value(u"id"_s).toString();
    if (id.isEmpty() || !m_workbench.showsDosi() || !m_windows.onScreen())
        return;
    if (m_canvas.follow(id, m_workbench.dosiCanvasShown(), m_settings.opensCanvas() && m_workbench.dosiTakesKeys()))
        m_workbench.setDosiCanvasShown(true);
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
