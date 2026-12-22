#include "presentation/SessionActionsModel.hpp"
#include "presentation/AccountModel.hpp"
#include "presentation/DesktopSettings.hpp"
#include "presentation/DesktopStateModel.hpp"
#include "presentation/DevicesModel.hpp"
#include "presentation/ProjectsModel.hpp"
#include "presentation/SessionCatalogModel.hpp"

#include <QFileInfo>
#include <QJSValue>
#include <QJsonArray>
#include <QUuid>

#include <algorithm>
#include <chrono>

using namespace Qt::StringLiterals;

namespace kodosi {
namespace {
CommandSink::Which opens(const QString& id)
{
    return [id](const QString& type, const QJsonObject& fields) {
        return type == "session.openRemote"_L1 && fields["sessionId"_L1] == id;
    };
}
}

SessionActionsModel::SessionActionsModel(CommandSink& commands, SessionCatalogModel& sessions, DesktopStateModel& desktop,
    DesktopSettings& settings, AccountModel& account, DevicesModel& devices, ProjectsModel& projects)
    : m_commands(commands)
    , m_sessions(sessions)
    , m_desktop(desktop)
    , m_settings(settings)
    , m_account(account)
    , m_devices(devices)
    , m_projects(projects)
{
    commands.hear("session.show"_L1, this, [this](const QJsonObject& event) {
        if (activate(event["sessionId"_L1].toString()))
            m_desktop.answerShowRequest();
    });
    connect(&sessions, &SessionCatalogModel::authoritativeSnapshotApplied, this, &SessionActionsModel::activatePendingLink);
    connect(&sessions, &SessionCatalogModel::authoritativeSnapshotApplied, this, &SessionActionsModel::showNotified);
    connect(&sessions, &SessionCatalogModel::sessionsHidden, this, [this](const QStringList& ids) {
        for (const auto& id : ids)
            minimize(id);
    });
    connect(&desktop, &DesktopStateModel::madeRoom, this, &SessionActionsModel::release);
    connect(&desktop, &DesktopStateModel::restored, this, [this](const QStringList& ids) {
        for (const auto& id : ids) {
            const auto* session = m_sessions.session(id);
            if (session && !session->restoredFrom.isEmpty())
                m_projects.followTerminal(session->restoredFrom, id);
            if (session && !session->local() && !opening(id))
                openRemote(id, true);
        }
    });
}

bool SessionActionsModel::busy() const
{
    return m_commands.asks(this,
        [](const QString& type, const QJsonObject&) { return type != "session.close"_L1 && type != "session.suggestBranch"_L1; });
}

QString SessionActionsModel::ask(QLatin1StringView type, QJsonObject fields, CommandSink::Answered answered)
{
    const auto id = m_commands.ask(type, std::move(fields), this, [this, answered = std::move(answered)](const CommandSink::Answer& answer) {
        emit busyChanged();
        if (answered)
            answered(answer);
        else if (!answer)
            m_commands.report(answer.error());
    });
    emit asked();
    emit busyChanged();
    return id;
}

bool SessionActionsModel::opening(const QString& id) const
{
    return m_commands.asks(this, opens(id));
}

bool SessionActionsModel::openRemote(const QString& id, bool quiet)
{
    return !ask("session.openRemote"_L1, { { u"sessionId"_s, id } }, [this, id, quiet](const CommandSink::Answer& answer) {
        if (answer)
            return;
        if (!quiet)
            m_commands.report(answer.error());
        if (m_activeLink && m_activeLink->sessionId == id) {
            m_activeLink.reset();
            activatePendingLink();
        }
    }).isEmpty();
}

bool SessionActionsModel::activate(const QString& id)
{
    return activateSession(id, false);
}

bool SessionActionsModel::activateSession(const QString& id, bool inProject)
{
    m_notified.reset();
    const auto* session = m_sessions.session(id);
    if (!session && m_account.signedIn()) {
        if (opening(id))
            return true;
        if (QUuid(id).isNull()) {
            m_commands.report(tr("The session link is invalid."));
            return false;
        }
        m_activeLink.reset();
        if (!m_desktop.roomFor(id) || !openRemote(id))
            return false;
        m_activeLink = DeepLinkDestination { .sessionId = id };
        return true;
    }
    if (!session || !session->canOpen()) {
        m_commands.report(session && !session->message.isEmpty() ? session->message : tr("This session is no longer available."));
        return false;
    }
    if (m_desktop.hasRoom(id) && !session->local() && !opening(id) && !openRemote(id, true))
        return false;
    if (!m_desktop.stageSession(id, !inProject))
        return false;
    emit activated(id);
    return true;
}

void SessionActionsModel::openNotified(const QString& id, const QString& activationToken)
{
    m_desktop.bringToFront(activationToken);
    m_desktop.dismissDialogs();
    m_notified = NotifiedSession { .sessionId = id, .until = QDeadlineTimer(std::chrono::seconds(30)) };
    showNotified();
}

void SessionActionsModel::showNotified()
{
    if (!m_notified || !m_sessions.hasAuthoritativeSnapshot())
        return;
    if (m_notified->until.hasExpired()) {
        m_notified.reset();
        return;
    }
    const auto id = m_notified->sessionId;
    const bool listShown = std::exchange(m_notified->listShown, true);
    for (const auto& candidate : { id, m_sessions.ownRestart(id) }) {
        if (const auto* session = m_sessions.session(candidate); session && session->canOpen() && activate(candidate))
            return;
    }
    if (listShown)
        return;
    m_desktop.setActiveView(DesktopStateModel::Sessions);
    m_desktop.setSidebarOpen(true);
}

bool SessionActionsModel::activateInProject(const QString& id)
{
    if (!activateSession(id, true))
        return false;
    m_projects.setPresentation(u"terminal"_s, id);
    m_projects.setPresentation(u"section"_s, 0);
    m_desktop.setActiveView(DesktopStateModel::Projects);
    return true;
}

void SessionActionsModel::showInProject(const QString& id, const QString& projectId)
{
    if (m_projects.selectedProjectId() != projectId)
        m_projects.open(projectId);
    activateInProject(id);
}

bool SessionActionsModel::minimize(const QString& id)
{
    if (!m_desktop.unstageSession(id))
        return false;
    release(id);
    return true;
}

void SessionActionsModel::release(const QString& id)
{
    if (m_activeLink && m_activeLink->sessionId == id)
        m_activeLink.reset();
    m_commands.forget(this, opens(id));
    emit busyChanged();
    dropRemote(id);
}

void SessionActionsModel::dropRemote(const QString& id)
{
    const auto* session = m_sessions.session(id);
    if (session && !session->local() && !m_desktop.stagedSessionIds().contains(id))
        m_commands.perform("session.disconnect"_L1, { { u"sessionId"_s, id } });
}

void SessionActionsModel::route(const DeepLinkDestination& destination)
{
    if ((m_activeLink && m_activeLink->sessionId == destination.sessionId)
        || std::ranges::contains(m_links, destination.sessionId, &DeepLinkDestination::sessionId))
        return;
    if (m_links.size() >= 32)
        return m_commands.report(tr("Too many session links wait to open."));
    m_links.append(destination);
    activatePendingLink();
}

void SessionActionsModel::activatePendingLink()
{
    for (const auto& id : m_projectCreations.keys()) {
        if (m_sessions.session(id))
            completeCreation(id, m_projectCreations.value(id));
    }
    if (!m_activeLink && !m_links.isEmpty())
        m_activeLink = m_links.takeFirst();
    if (!m_activeLink)
        return;
    const auto id = m_activeLink->sessionId;
    if (m_sessions.session(id)) {
        m_activeLink.reset();
        if (!activate(id))
            dropRemote(id);
        activatePendingLink();
        return;
    }
    if (m_account.finalizing())
        return;
    if (!m_account.signedIn()) {
        m_commands.report(tr("Sign in to open the linked session."));
        m_desktop.setActiveView(DesktopStateModel::Settings);
        return;
    }
    activate(id);
}

QString SessionActionsModel::start(QJsonObject fields, CommandSink::Answered answered)
{
    for (const auto& key : fields.keys()) {
        if (fields[key].isString() && fields[key].toString().isEmpty())
            fields.remove(key);
    }
    if (fields.contains("name"_L1) && !ProjectsModel::validName(fields.value("name"_L1).toString())) {
        m_commands.report(tr("Use a name of 1 to 128 UTF-8 bytes."));
        return {};
    }
    const auto projectId = fields.value("projectId"_L1).toString();
    const auto directory = fields.value("workingDir"_L1).toString();
    const bool here = !fields.contains("computer"_L1);
    const bool branches = fields.contains("branch"_L1);
    if (branches && !m_settings.branchFolder().isEmpty())
        fields.insert("worktrees"_L1, m_settings.branchFolder());
    if (m_startSize && projectId.isEmpty() && here) {
        if (const auto size = m_startSize(); !size.isEmpty())
            fields.insert("size"_L1, size);
    }
    const auto request = ask("session.create"_L1, std::move(fields),
        [this, projectId, answered = std::move(answered)](const CommandSink::Answer& answer) {
            if (answered)
                answered(answer);
            if (!answer)
                m_commands.report(answer.error());
            else if (const auto id = answer->value("sessionId"_L1).toString(); !id.isEmpty())
                completeCreation(id, projectId);
        });
    if (!request.isEmpty() && here && !branches)
        m_settings.setWorkingDirectory(directory);
    return request;
}

void SessionActionsModel::completeCreation(const QString& id, const QString& projectId)
{
    const bool listed = m_sessions.session(id);
    if (projectId.isEmpty() && listed) {
        activate(id);
    } else if (projectId.isEmpty()) {
        m_activeLink = DeepLinkDestination { .sessionId = id };
    } else if (listed) {
        m_projectCreations.remove(id);
        showInProject(id, projectId);
    } else {
        m_projectCreations.insert(id, projectId);
    }
}

bool SessionActionsModel::create(const QString& directory, const QString& command, const QString& computer, const QString& name)
{
    return !start({ { u"name"_s, name.trimmed() }, { u"workingDir"_s, directory }, { u"command"_s, command.trimmed() },
                      { u"computer"_s, computer } }).isEmpty();
}

QString SessionActionsModel::launch(const QString& computer, const QString& directory, const QString& projectId,
    const QVariantMap& agent, const QString& install)
{
    const auto chosen = m_draft.computer();
    const bool reachable = computer.isEmpty() || (m_account.online() && std::ranges::any_of(m_devices.computers(), [&](const QVariant& entry) {
        return entry.toMap().value(u"deviceId"_s).toString() == computer;
    }));
    if (busy() || !reachable || (chosen.isValid() && chosen.toString() != computer))
        return {};
    using Input = LaunchDraft::Input;
    const auto input = !install.isEmpty() ? Input::Install : agent.isEmpty() ? Input::Command : Input::Prompt;
    const auto folder = m_draft.folders().value(computer, directory).toString();
    m_draft.setFolder(computer, folder);
    QJsonObject fields { { u"computer"_s, computer }, { u"workingDir"_s, folder }, { u"projectId"_s, projectId } };
    if (input == Input::Prompt) {
        fields.insert("prompt"_L1, m_draft.prompt().trimmed());
        fields.insert("agent"_L1, QJsonObject::fromVariantMap(agent));
    } else {
        fields.insert("command"_L1, input == Input::Install ? install : m_draft.command().trimmed());
    }
    return start(std::move(fields), [this, input, sent = m_draft.words()](const CommandSink::Answer& answer) {
        if (answer && m_draft.finish(sent, input))
            emit launched(answer->value("requestId"_L1).toString());
    });
}

bool SessionActionsModel::createInFolder(const QString& key)
{
    const auto groups = m_sessions.folderGroups();
    const auto group = std::ranges::find_if(
        groups, [&](const QVariant& entry) { return entry.toMap().value(u"key"_s).toString() == key; });
    if (group == groups.end())
        return false;
    const auto text = [folder = group->toMap()](const QString& field) { return folder.value(field).toString(); };
    return !start({ { u"workingDir"_s, text(u"directory"_s) }, { u"computer"_s, text(u"computerId"_s) }, { u"like"_s, text(u"like"_s) } })
                .isEmpty();
}

bool SessionActionsModel::createSameAgent()
{
    const auto* selected = m_sessions.session(m_desktop.selectedSessionId());
    return openQuick(selected && selected->local() && !selected->program.isEmpty() ? selected->id : QString {});
}

// What the person types before the session is there goes to it, or nowhere.
bool SessionActionsModel::openQuick(const QString& like)
{
    if (m_typeAhead.holding() || !m_desktop.roomFor(CommandSink::newId()))
        return false;
    const auto* selected = m_sessions.session(m_desktop.selectedSessionId());
    const auto folder = selected && selected->local() ? selected->workingDirectory : QString();
    const auto keys = m_typeAhead.hold(m_desktop.window());
    return !start({ { u"like"_s, like },
                      { u"workingDir"_s, QFileInfo(folder).isDir() ? folder : m_settings.effectiveWorkingDirectory() } },
        [this, keys](const CommandSink::Answer& answer) {
            m_typeAhead.expect(keys, answer ? answer->value("sessionId"_L1).toString() : QString {});
        }).isEmpty();
}

void SessionActionsModel::giveTypedKeys(const QString& id, QObject* target, const QJSValue& accepts)
{
    m_typeAhead.deliver(id, target, [accepts] {
        const auto result = accepts.call();
        return result.isBool() && result.toBool();
    });
}

bool SessionActionsModel::createOnBranch(const QString& directory, const QString& branch)
{
    const auto name = branch.trimmed();
    return !directory.isEmpty() && !name.isEmpty()
        && !start({ { u"name"_s, name }, { u"workingDir"_s, directory }, { u"branch"_s, name } }).isEmpty();
}

void SessionActionsModel::suggestBranch()
{
    ask("session.suggestBranch"_L1, {}, [this](const CommandSink::Answer& answer) {
        if (answer)
            emit branchSuggested(answer->value("branch"_L1).toString());
    });
}

bool SessionActionsModel::resume(const QString& provider, const QString& nativeConversationId, const QString& workingDirectory)
{
    const QJsonObject conversation { { u"provider"_s, provider }, { u"nativeConversationId"_s, nativeConversationId } };
    return !start({ { u"workingDir"_s, workingDirectory }, { u"resume"_s, conversation } }).isEmpty();
}

bool SessionActionsModel::act(QLatin1StringView type, const QString& id, QJsonObject fields, CommandSink::Answered answered)
{
    const auto* session = m_sessions.session(id);
    if (!m_sessions.hasAuthoritativeSnapshot() || !session || session->blocked()) {
        m_commands.report(tr("You cannot do this in the selected session."));
        return false;
    }
    fields.insert("sessionId"_L1, id);
    fields.insert("expectedRuntimeIncarnationId"_L1, session->incarnationId);
    return !ask(type, std::move(fields), std::move(answered)).isEmpty();
}

bool SessionActionsModel::owns(const QString& id)
{
    if (const auto* session = m_sessions.session(id); session && session->isOwner)
        return true;
    m_commands.report(tr("You cannot do this in the selected session."));
    return false;
}

bool SessionActionsModel::close(const QString& id)
{
    const bool closing = act("session.close"_L1, id, {}, [this, id](const CommandSink::Answer& answer) {
        if (answer)
            return;
        m_desktop.cancelClosing(id);
        m_commands.report(answer.error());
    });
    if (closing)
        m_desktop.noteClosing(id);
    return closing;
}

bool SessionActionsModel::rename(const QString& id, const QString& name)
{
    const auto* session = m_sessions.session(id);
    if (!ProjectsModel::validName(name) || (session && session->name == name.trimmed()))
        return false;
    return act("session.rename"_L1, id, { { u"name"_s, name.trimmed() } });
}

bool SessionActionsModel::changeAgent(const QString& id, const QVariantMap& change)
{
    return !change.isEmpty() && act("session.agent"_L1, id, { { u"change"_s, QJsonObject::fromVariantMap(change) } });
}

bool SessionActionsModel::input(const QString& id, const QString& text)
{
    return !text.isEmpty() && act("session.input"_L1, id, { { u"text"_s, text } });
}

bool SessionActionsModel::paste(const QString& id, const QJsonObject& content)
{
    return act("session.paste"_L1, id, content, [this, id](const CommandSink::Answer& answer) {
        if (!answer)
            emit m_sessions.sendFailed(id, answer.error().message);
    });
}

bool SessionActionsModel::pastePicture(const QString& id, const QString& path)
{
    return !path.isEmpty() && paste(id, { { u"pictures"_s, QJsonArray { path } } });
}

bool SessionActionsModel::pasteFiles(const QString& id, const QStringList& paths)
{
    return !paths.isEmpty() && paste(id, { { u"files"_s, QJsonArray::fromStringList(paths) } });
}

void SessionActionsModel::pickFace(const QString& id, const QString& face)
{
    m_commands.perform("session.face"_L1, { { u"sessionId"_s, id }, { u"face"_s, face } });
}

void SessionActionsModel::markUnread(const QString& id, bool unread)
{
    m_commands.perform("session.unread"_L1, { { u"sessionId"_s, id }, { u"unread"_s, unread } });
}

bool SessionActionsModel::share(const QString& id, const QStringList& users, const QStringList& expectedUsers)
{
    if (!m_account.signedIn()) {
        m_commands.report(tr("Sign in before you share a session."));
        return false;
    }
    return owns(id)
        && act("session.share"_L1, id,
            { { u"userIds"_s, QJsonArray::fromStringList(users) }, { u"expectedUserIds"_s, QJsonArray::fromStringList(expectedUsers) } });
}

bool SessionActionsModel::attach(const QString& id, const QString& projectId, CommandSink::Answered answered)
{
    if (!owns(id))
        return false;
    const auto nullable = [](const QString& project) { return project.isEmpty() ? QJsonValue() : QJsonValue(project); };
    const auto* session = m_sessions.session(id);
    return act("session.attachProject"_L1, id,
        { { u"projectId"_s, nullable(projectId) }, { u"expectedProjectId"_s, nullable(session->projectId) },
            { u"expectedUserIds"_s, QJsonArray::fromStringList(session->sharedWith) } },
        std::move(answered));
}

bool SessionActionsModel::attachProject(const QString& id, const QString& projectId)
{
    return attach(id, projectId);
}

bool SessionActionsModel::dropOnProject(const QString& id, const QString& projectId)
{
    const auto* session = m_sessions.session(id);
    if (projectId.isEmpty() || !session || !session->isOwner || session->projectId == projectId)
        return false;
    return attach(id, projectId, [this, id, projectId](const CommandSink::Answer& answer) {
        if (answer)
            showInProject(id, projectId);
        else
            m_commands.report(answer.error());
    });
}

void SessionActionsModel::reset(bool clearLinks)
{
    m_typeAhead.drop();
    m_draft.clear();
    if (clearLinks) {
        m_projectCreations.clear();
        m_activeLink.reset();
        m_links.clear();
        m_notified.reset();
    }
}
}
