#include "presentation/sessions/SessionOpener.hpp"
#include "presentation/AppWindows.hpp"
#include "presentation/projects/ProjectsModel.hpp"
#include "presentation/sessions/SessionCatalogModel.hpp"
#include "presentation/sessions/StageModel.hpp"
#include "runtime/CommandSink.hpp"

#include <QJSValue>
#include <QJsonObject>

#include <chrono>
#include <utility>

using namespace Qt::StringLiterals;

namespace kodosi {
namespace {

CommandSink::Which connects(const QString& id)
{
    return [id](const QString& type, const QJsonObject& fields) {
        return type == "session.openRemote"_L1 && fields["sessionId"_L1] == id;
    };
}

}

SessionOpener::SessionOpener(CommandSink& commands, SessionCatalogModel& sessions, StageModel& stage, WorkbenchModel& workbench,
    AppWindows& windows, ProjectsModel& projects)
    : m_commands(commands)
    , m_sessions(sessions)
    , m_stage(stage)
    , m_workbench(workbench)
    , m_windows(windows)
    , m_projects(projects)
{
    commands.hear("session.show"_L1, this, [this](const QJsonObject& event) {
        m_windows.answerShowRequest();
        showWhenListed(event["sessionId"_L1].toString(), place());
    });
    connect(&sessions, &SessionCatalogModel::received, this, &SessionOpener::showAwaited);
    connect(&sessions, &SessionCatalogModel::received, this, &SessionOpener::showNotified);
    connect(&stage, &StageModel::left, this, &SessionOpener::release);
    connect(&stage, &StageModel::restored, this, [this](const QStringList& ids) {
        for (const auto& id : ids) {
            const auto* session = m_sessions.session(id);
            if (session && !session->restoredFrom.isEmpty())
                m_projects.followTerminal(session->restoredFrom, id);
            if (session && !session->local() && !connecting(id))
                connectRemote(id);
        }
    });
}

bool SessionOpener::connecting(const QString& id) const
{
    return m_commands.asks(this, connects(id));
}

// Its place in the list says why it does not connect.
bool SessionOpener::connectRemote(const QString& id)
{
    return !m_commands.ask("session.openRemote"_L1, { { u"sessionId"_s, id } }, this, [](const CommandSink::Answer&) { }).isEmpty();
}

bool SessionOpener::show(const QString& id)
{
    m_notified.reset();
    emit asked();
    const auto* session = m_sessions.session(id);
    if (!session || !session->canOpen) {
        m_commands.report(session && !session->message.isEmpty() ? session->message : tr("This session is no longer available."));
        return false;
    }
    if (m_stage.hasRoom(id) && !session->local() && !connecting(id) && !connectRemote(id))
        return false;
    return m_stage.show(id);
}

bool SessionOpener::activate(const QString& id)
{
    if (!show(id))
        return false;
    m_workbench.setPage(WorkbenchModel::Sessions);
    giveKeyboard(id);
    return true;
}

bool SessionOpener::activateInProject(const QString& id, const QString& projectId)
{
    if (!show(id))
        return false;
    if (!projectId.isEmpty() && projectId != m_projects.selectedProjectId())
        m_projects.open(projectId);
    m_projects.setPresentation(u"terminal"_s, id);
    m_projects.setPresentation(u"section"_s, 0);
    m_workbench.setPage(WorkbenchModel::Projects);
    giveKeyboard(id);
    return true;
}

void SessionOpener::activateNext(int offset)
{
    m_stage.selectNext(offset);
    giveKeyboard(m_stage.selected());
}

void SessionOpener::giveKeyboard(const QString& id)
{
    holdKeys(id);
    emit activated(id);
}

SessionOpener::Place SessionOpener::place() const
{
    return { .page = m_workbench.page(), .projectId = m_projects.selectedProjectId() };
}

void SessionOpener::showWhenListed(const QString& id, const Place& askedFrom, const QString& projectId)
{
    m_awaited.insert(id, { .askedFrom = askedFrom, .projectId = projectId });
    showAwaited();
}

void SessionOpener::showAwaited()
{
    for (const auto& id : m_awaited.keys()) {
        if (!m_sessions.session(id))
            continue;
        const auto [askedFrom, projectId] = m_awaited.take(id);
        const bool stayed = askedFrom == place();
        // Someone who types ahead for it waits for it. Otherwise it leaves the keyboard where the person writes.
        if (stayed && !projectId.isEmpty())
            activateInProject(id, projectId);
        else if (stayed && m_typeAhead.holdsFor(id))
            activate(id);
        else if (show(id) && stayed)
            m_workbench.setPage(WorkbenchModel::Sessions);
    }
}

void SessionOpener::openNotified(const QString& id, const QString& activationToken)
{
    m_windows.bringToFront(activationToken);
    m_windows.dismissDialogs();
    m_notified = Notified { .sessionId = id, .until = QDeadlineTimer(std::chrono::seconds(30)) };
    showNotified();
}

void SessionOpener::showNotified()
{
    if (!m_notified)
        return;
    if (m_notified->until.hasExpired()) {
        m_notified.reset();
        return;
    }
    const auto id = m_notified->sessionId;
    for (const auto& candidate : { id, m_sessions.ownRestart(id) }) {
        if (const auto* session = m_sessions.session(candidate); session && session->canOpen && activate(candidate))
            return;
    }
    // Only a complete list says that the session is not there, and without the server no list is complete.
    if (!m_sessions.complete() || std::exchange(m_notified->listShown, true))
        return;
    m_workbench.setPage(WorkbenchModel::Sessions);
    m_workbench.setSidebarOpen(true);
}

void SessionOpener::release(const QString& id)
{
    m_awaited.remove(id);
    m_commands.forget(this, connects(id));
    const auto* session = m_sessions.session(id);
    if (session && !session->local() && !m_stage.staged().contains(id))
        m_commands.perform("session.disconnect"_L1, { { u"sessionId"_s, id } });
}

void SessionOpener::reset()
{
    m_awaited.clear();
    m_typeAhead.drop();
}

void SessionOpener::holdKeys(const QString& id)
{
    m_typeAhead.hold(m_windows.main(), id);
}

void SessionOpener::loseTypedKeys(const QString& id)
{
    m_typeAhead.lose(m_windows.main(), id);
}

void SessionOpener::moveKeys(const QString& started, const QString& id)
{
    m_typeAhead.follow(started, id);
}

void SessionOpener::giveTypedKeys(const QString& id, QObject* target, const QJSValue& accepts)
{
    m_typeAhead.deliver(id, target, [accepts] {
        const auto result = accepts.call();
        return result.isBool() && result.toBool();
    });
}

}
