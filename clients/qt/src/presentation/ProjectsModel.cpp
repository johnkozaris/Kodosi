#include "presentation/ProjectsModel.hpp"
#include "presentation/DesktopStateModel.hpp"
#include "presentation/SessionCatalogModel.hpp"
#include "presentation/Workspace.hpp"

#include <QJsonArray>
#include <QJsonValue>
#include <QGuiApplication>
#include <QClipboard>
#include <QDateTime>
#include <QSet>
#include <algorithm>
#include <utility>

namespace kodosi {
namespace {

QVariantMap mergedContent(const QVariantMap& previous, QVariantMap next, bool earlier)
{
    const auto sequence = QStringLiteral("sequence");
    const auto current = previous.value(sequence).toULongLong();
    const auto incoming = next.value(sequence).toULongLong();
    if (!previous.isEmpty() && (incoming < current || (earlier && incoming == current))) {
        // A history page includes repositories as of its read. Prefer live data at the same sequence.
        next.insert(QStringLiteral("repositories"), previous.value(QStringLiteral("repositories")));
        next.insert(sequence, current);
    }
    const auto cleared = std::max(previous.value(QStringLiteral("clearedPosition")).toULongLong(),
        next.value(QStringLiteral("clearedPosition")).toULongLong());
    if (previous.contains(QStringLiteral("hasOlder")))
        next.insert(QStringLiteral("hasOlder"), previous.value(QStringLiteral("hasOlder")).toBool() && next.value(QStringLiteral("hasOlder")).toBool());
    if (previous.value(QStringLiteral("historyTrimmed")).toBool())
        next.insert(QStringLiteral("historyTrimmed"), true);
    QMap<QString, QVariant> messages;
    for (const auto& value : previous.value(QStringLiteral("messages")).toList())
        messages.insert(value.toMap().value(QStringLiteral("id")).toString(), value);
    for (const auto& value : next.value(QStringLiteral("messages")).toList()) {
        const auto message = value.toMap();
        const auto id = message.value(QStringLiteral("id")).toString();
        if (message.value(QStringLiteral("deleted")).toBool() || !messages.contains(id)
            || (!earlier && !messages.value(id).toMap().value(QStringLiteral("deleted")).toBool()))
            messages.insert(id, value);
    }
    for (const auto& value : next.take(QStringLiteral("replacements")).toList()) {
        const auto id = value.toMap().value(QStringLiteral("id")).toString();
        if (messages.contains(id))
            messages.insert(id, value);
    }
    QVariantList ordered;
    for (const auto& value : std::as_const(messages)) {
        if (value.toMap().value(QStringLiteral("position")).toULongLong() > cleared)
            ordered.append(value);
    }
    std::sort(ordered.begin(), ordered.end(), [](const QVariant& a, const QVariant& b) {
        return a.toMap().value(QStringLiteral("position")).toULongLong() < b.toMap().value(QStringLiteral("position")).toULongLong();
    });
    next.insert(QStringLiteral("messages"), ordered);
    next.insert(QStringLiteral("clearedPosition"), cleared);
    QVariantMap tasks;
    const auto version = QStringLiteral("version");
    for (const auto& value : previous.value(QStringLiteral("tasks")).toList() + next.take(QStringLiteral("tasks")).toList()) {
        const auto task = value.toMap();
        const auto id = task.value(QStringLiteral("id")).toString();
        if (tasks.value(id).toMap().value(version).toULongLong() <= task.value(version).toULongLong())
            tasks.insert(id, value);
    }
    next.insert(QStringLiteral("tasks"), tasks.values());
    return next;
}

quint64 lastPosition(const QVariantMap& content)
{
    const auto messages = content.value(QStringLiteral("messages")).toList();
    return messages.isEmpty() ? 0 : messages.last().toMap().value(QStringLiteral("position")).toULongLong();
}

}

ProjectsModel::ProjectsModel(Workspace& workspace, SessionCatalogModel& sessions)
    : isFront([] { return QGuiApplication::applicationState() == Qt::ApplicationActive; })
    , m_workspace(workspace)
    , m_sessions(sessions)
{
    connect(&sessions, &SessionCatalogModel::authorityStateChanged, this, &ProjectsModel::refreshSessions);
    connect(&workspace.m_desktop, &DesktopStateModel::activeViewChanged, this, &ProjectsModel::readWatched,
        Qt::QueuedConnection);
    connect(qGuiApp, &QGuiApplication::applicationStateChanged, this, &ProjectsModel::readWatched);
}

bool ProjectsModel::watching(const QString& projectId) const
{
    const auto view = m_presentations.value(projectId);
    return !projectId.isEmpty() && projectId == m_selectedId && m_workspace.m_desktop.activeView() == DesktopStateModel::Projects
        && view.value(QStringLiteral("conversation"), true).toBool() && view.value(QStringLiteral("followLatest"), true).toBool()
        && isFront();
}

void ProjectsModel::readWatched()
{
    const auto before = std::exchange(m_reading, watching(m_selectedId) ? m_selectedId : QString {});
    see(m_selectedId, m_reading != before);
    seeSection();
}

void ProjectsModel::see(const QString& projectId, bool startedReading)
{
    if (!watching(projectId) || !m_memberships.contains(projectId))
        return;
    auto& membership = m_memberships[projectId];
    const auto latest = lastPosition(membership.content);
    if (latest <= membership.seen && !(startedReading && unreadProjects().contains(projectId)))
        return;
    if (m_workspace.sendUntracked(QStringLiteral("project.seen"),
            { { QStringLiteral("projectId"), projectId }, { QStringLiteral("position"), static_cast<qint64>(latest) },
                { QStringLiteral("looking"), startedReading } }))
        membership.seen = latest;
}

QStringList ProjectsModel::unreadProjects() const
{
    QStringList result;
    for (const auto& value : m_projects) {
        const auto project = value.toMap();
        if (project.value(QStringLiteral("unread")).toBool())
            result.append(project.value(QStringLiteral("id")).toString());
    }
    return result;
}

bool ProjectsModel::busy() const
{
    return std::ranges::any_of(m_workspace.m_pending, [](const Workspace::Pending& pending) {
        return pending.domain == Workspace::PendingDomain::Project && pending.action != QStringLiteral("issues");
    });
}

QStringList ProjectsModel::sessionIds() const
{
    QStringList result;
    if (m_selectedId.isEmpty() || !m_sessions.hasAuthoritativeSnapshot())
        return result;
    for (const auto& session : m_sessions.all()) {
        if (session.projectId == m_selectedId && session.status != QStringLiteral("closing"))
            result.append(session.id);
    }
    return result;
}

void ProjectsModel::refreshSessions()
{
    const auto next = sessionIds();
    if (next == m_sessionIds)
        return;
    m_sessionIds = next;
    emit selectionChanged();
}

void ProjectsModel::create(const QString& name)
{
    if (!Workspace::validName(name)) {
        m_workspace.setError(tr("Use a name of 1 to 128 UTF-8 bytes."));
        return;
    }
    m_workspace.sendTracked(Workspace::PendingDomain::Project, QStringLiteral("project.create"),
        { { QStringLiteral("name"), name.trimmed() } });
}

void ProjectsModel::applyCatalog(const QJsonObject& event)
{
    m_projects = event.value(QStringLiteral("projects")).toArray().toVariantList();
    m_invitations = event.value(QStringLiteral("invitations")).toArray().toVariantList();
    const bool truncated = event.value(QStringLiteral("projectsTruncated")).toBool();
    m_catalogTruncated = truncated || event.value(QStringLiteral("invitationsTruncated")).toBool();
    m_listed = true;
    QSet<QString> present;
    for (const auto& project : std::as_const(m_projects)) {
        const auto id = project.toMap().value(QStringLiteral("id")).toString();
        present.insert(id);
        m_memberships.tryEmplace(id);
    }
    if (!truncated) {
        for (const auto& id : m_memberships.keys()) {
            if (!present.contains(id))
                retire(id);
        }
    }
    emit catalogChanged();
    if (!m_selectedId.isEmpty())
        open(truncated || present.contains(m_selectedId) ? m_selectedId : QString {});
}

void ProjectsModel::retire(const QString& id)
{
    m_memberships.remove(id);
    // Keep unsent text and outstanding writes. Reads from this membership cannot follow a rejoin.
    if (m_workspace.m_pending.removeIf([&id](const auto& entry) {
            return entry->projectId == id
                && (entry->action == QStringLiteral("read") || entry->action == QStringLiteral("issues"));
        }))
        m_workspace.notifyBusy();
    auto view = m_presentations.take(id);
    view.removeIf([](QVariantMap::iterator entry) {
        const auto& key = entry.key();
        return key != QStringLiteral("message") && key != QStringLiteral("pendingPost")
            && key != QStringLiteral("returnedPost") && !key.startsWith(QStringLiteral("task"))
            && !key.startsWith(QStringLiteral("note."));
    });
    if (!view.isEmpty())
        m_presentations.insert(id, std::move(view));
    if (m_selectedId == id)
        open({});
}

void ProjectsModel::clearSelection()
{
    m_selected.clear();
    m_members.clear();
    m_issuesByRepository.clear();
    emit issuesChanged();
    m_repositoryRequest.clear();
    m_repositoryChoices.clear();
    emit repositoryChoicesChanged();
}

void ProjectsModel::open(const QString& id)
{
    const bool changed = m_selectedId != id;
    m_selectedId = id;
    if (changed) {
        clearSelection();
        for (const auto& project : std::as_const(m_projects)) {
            if (project.toMap().value(QStringLiteral("id")).toString() == id) {
                m_selected = project.toMap();
                break;
            }
        }
        refreshMessages();
    }
    m_sessionIds = sessionIds();
    emit presentationChanged();
    if (changed) emit contentChanged();
    emit selectionChanged();
    readWatched();
    m_workspace.m_pending.removeIf([this](const auto& entry) {
        return entry->operation == QStringLiteral("project.open")
            || (entry->action == QStringLiteral("issues") && entry->projectId != m_selectedId);
    });
    m_workspace.notifyBusy();
    if (id.isEmpty() && m_workspace.m_desktop.activeView() == DesktopStateModel::Projects)
        m_workspace.m_desktop.setActiveView(DesktopStateModel::Sessions);
    if (!id.isEmpty()) {
        m_workspace.sendTracked(Workspace::PendingDomain::Project, QStringLiteral("project.open"),
            { { QStringLiteral("projectId"), id } }, {}, id);
    }
}

void ProjectsModel::opened(const QString& id, const QJsonObject& event)
{
    if (id != m_selectedId || event.value(QStringLiteral("projectId")).toString() != id)
        return;
    // A project opened directly can be outside the visible portion of a truncated list.
    m_memberships.tryEmplace(id);
    m_selected = event.value(QStringLiteral("project")).toObject().toVariantMap();
    m_members = event.value(QStringLiteral("members")).toArray().toVariantList();
    emit selectionChanged();
    act({ { QStringLiteral("type"), QStringLiteral("read") } });
}

void ProjectsModel::command(QString type, QJsonObject values)
{
    if (m_selectedId.isEmpty())
        return;
    values.insert(QStringLiteral("projectId"), m_selectedId);
    m_workspace.sendTracked(
        Workspace::PendingDomain::Project, std::move(type), std::move(values), {}, m_selectedId);
}

void ProjectsModel::rename(const QString& name)
{
    if (!Workspace::validName(name)) {
        m_workspace.setError(tr("Use a name of 1 to 128 UTF-8 bytes."));
        return;
    }
    command(QStringLiteral("project.rename"), { { QStringLiteral("name"), name.trimmed() } });
}

void ProjectsModel::remove()
{
    command(QStringLiteral("project.delete"));
}

void ProjectsModel::invite(const QString& userId)
{
    command(QStringLiteral("project.invite"), { { QStringLiteral("userId"), userId } });
}

void ProjectsModel::removeMember(const QString& userId)
{
    command(QStringLiteral("project.removeMember"), { { QStringLiteral("userId"), userId } });
}

void ProjectsModel::leave()
{
    command(QStringLiteral("project.leave"));
}

void ProjectsModel::acceptInvitation(const QString& id)
{
    QString projectId;
    for (const auto& entry : m_invitations) {
        if (entry.toMap().value(QStringLiteral("id")).toString() == id) { projectId = entry.toMap().value(QStringLiteral("projectId")).toString(); break; }
    }
    m_workspace.sendTracked(Workspace::PendingDomain::Project,
        QStringLiteral("project.invitation.accept"),
        { { QStringLiteral("invitationId"), id } }, {}, projectId);
}

void ProjectsModel::declineInvitation(const QString& id)
{
    m_workspace.sendTracked(Workspace::PendingDomain::Project,
        QStringLiteral("project.invitation.reject"),
        { { QStringLiteral("invitationId"), id } });
}

void ProjectsModel::markUnread(const QString& projectId, bool unread)
{
    if (!unread && m_presentations[projectId].remove(QStringLiteral("unread")) > 0 && projectId == m_selectedId)
        emit presentationChanged();
    m_workspace.sendUntracked(QStringLiteral("project.unread"),
        { { QStringLiteral("projectId"), projectId }, { QStringLiteral("unread"), unread } });
}

void ProjectsModel::submitTask(const QVariantMap& action)
{
    // Making a task from a chat message never submits the draft in the Tasks tab.
    const auto revision = QStringLiteral("taskRevision");
    submit(action, { { revision, presentation().value(revision) } });
}

void ProjectsModel::act(const QVariantMap& action)
{
    submit(action, {});
}

void ProjectsModel::submit(const QVariantMap& action, QVariantMap context)
{
    if (m_selectedId.isEmpty()) return;
    const auto kind = action.value(QStringLiteral("type")).toString();
    const auto post = kind == QStringLiteral("post");
    if (post && (presentation().contains(QStringLiteral("pendingPost")) || presentation().contains(QStringLiteral("returnedPost"))
            || action.value(QStringLiteral("text")).toString().trimmed().isEmpty()))
        return;
    if (kind == QStringLiteral("issues")) {
        const auto key = QStringLiteral("repositoryId");
        const auto repo = action.value(key).toString();
        if (repo.isEmpty() || m_issuesByRepository.value(repo).toMap().value(QStringLiteral("loading")).toBool())
            return;
        context.insert(key, repo);
    } else {
        setPresentation(QStringLiteral("failure"), QString {});
    }
    if (kind == QStringLiteral("read") && action.contains(QStringLiteral("before"))) {
        for (const auto& pending : std::as_const(m_workspace.m_pending)) {
            if (pending.projectId == m_selectedId && pending.context.contains(QStringLiteral("before")))
                return;
        }
        context.insert(QStringLiteral("before"), action.value(QStringLiteral("before")));
    } else if (post)
        context.insert(QStringLiteral("message"), presentation().value(QStringLiteral("message")));
    else if (kind == QStringLiteral("updateTask") && action.contains(QStringLiteral("note")))
        context.insert(QStringLiteral("note.") + action.value(QStringLiteral("taskId")).toString(), action.value(QStringLiteral("note")));
    const auto id = m_workspace.sendTracked(Workspace::PendingDomain::Project, QStringLiteral("project.act"),
        { { QStringLiteral("projectId"), m_selectedId }, { QStringLiteral("action"), QJsonObject::fromVariantMap(action) } },
        {}, m_selectedId, false, std::move(context));
    if (id.isEmpty())
        return;
    if (kind == QStringLiteral("issues")) {
        m_issuesByRepository.insert(action.value(QStringLiteral("repositoryId")).toString(),
            QVariantMap { { QStringLiteral("loading"), true } });
        emit issuesChanged();
    }
    if (!post)
        return;
    auto& view = m_presentations[m_selectedId];
    view.remove(QStringLiteral("message"));
    view.remove(QStringLiteral("unread"));
    view.insert(QStringLiteral("followLatest"), true);
    view.insert(QStringLiteral("pendingPost"), QVariantMap {
        { QStringLiteral("id"), id }, { QStringLiteral("authorId"), m_workspace.account().userId() },
        { QStringLiteral("authorName"), m_workspace.account().displayName() },
        { QStringLiteral("text"), action.value(QStringLiteral("text")) },
        { QStringLiteral("createdAt"), QDateTime::currentDateTimeUtc().toString(Qt::ISODateWithMs) },
        { QStringLiteral("pending"), true } });
    emit presentationChanged();
    refreshMessages();
    readWatched();
}

void ProjectsModel::refreshMessages()
{
    auto messages = content().value(QStringLiteral("messages")).toList();
    if (const auto pending = presentation().value(QStringLiteral("pendingPost")); pending.isValid())
        messages.append(pending);
    if (messages != m_messages) {
        m_messages = std::move(messages);
        emit messagesChanged();
    }
}

void ProjectsModel::resolvePost(bool restore)
{
    auto& view = m_presentations[m_selectedId];
    const auto returned = view.take(QStringLiteral("returnedPost")).toMap();
    if (returned.isEmpty())
        return;
    if (restore) {
        const auto draft = view.value(QStringLiteral("message")).toString();
        const auto original = returned.value(QStringLiteral("text")).toString();
        view.insert(QStringLiteral("message"), draft.isEmpty() ? original : original + QLatin1Char('\n') + draft);
    }
    emit presentationChanged();
}

void ProjectsModel::listRepositories()
{
    if (m_selectedId.isEmpty()) return;
    m_repositoryChoices = { { QStringLiteral("loading"), true } };
    emit repositoryChoicesChanged();
    m_repositoryRequest = m_workspace.sendRequest(QStringLiteral("repositories.list"), { { QStringLiteral("projectId"), m_selectedId } });
    if (m_repositoryRequest.isEmpty()) {
        m_repositoryChoices = { { QStringLiteral("failure"), tr("Kodosi could not ask for the repositories.") } };
        emit repositoryChoicesChanged();
    }
}

void ProjectsModel::setPresentation(const QString& key, const QVariant& value)
{
    if (m_selectedId.isEmpty()) return;
    auto& state = m_presentations[m_selectedId];
    if (state.value(key) == value) return;
    state.insert(key, value);
    if (key == QStringLiteral("taskTitle") || key == QStringLiteral("taskDescription")
        || key == QStringLiteral("taskRepositories") || key == QStringLiteral("taskIssueRepository"))
        state.insert(QStringLiteral("taskRevision"), state.value(QStringLiteral("taskRevision")).toULongLong() + 1);
    if ((key == QStringLiteral("conversation") || key == QStringLiteral("followLatest")) && value.toBool())
        state.remove(QStringLiteral("unread"));
    emit presentationChanged();
    if (key == QStringLiteral("conversation") || key == QStringLiteral("followLatest"))
        readWatched();
    if (key == QStringLiteral("section"))
        seeSection();
}

void ProjectsModel::followTerminal(const QString& replaced, const QString& id)
{
    bool changed = false;
    for (auto& state : m_presentations) {
        if (state.value(QStringLiteral("terminal")).toString() == replaced) {
            state.insert(QStringLiteral("terminal"), id);
            changed = true;
        }
    }
    if (changed)
        emit presentationChanged();
}

void ProjectsModel::completeAction(const QString& projectId, const QJsonObject& event, const QVariantMap& submitted)
{
    const auto action = event.value(QStringLiteral("action")).toString();
    if (action == QStringLiteral("read")) {
        auto content = event.value(QStringLiteral("content")).toObject();
        if (content.value(QStringLiteral("projectId")).toString() == projectId) {
            const auto replacements = QStringLiteral("replacements");
            auto changes = content.value(replacements).toArray();
            for (const auto& change : submitted.value(replacements).toMap())
                changes.append(QJsonValue::fromVariant(change));
            content.insert(replacements, changes);
            applyContent(content, true);
        }
        return;
    }
    // A project.error carries only the request ID, so use the repository that issued the read.
    const auto repo = submitted.value(QStringLiteral("repositoryId")).toString();
    if (!repo.isEmpty()) {
        if (projectId != m_selectedId)
            return;
        QVariantMap list;
        if (event.value(QStringLiteral("type")) == QStringLiteral("project.error"))
            list.insert(QStringLiteral("failure"), event.value(QStringLiteral("message")).toString());
        else if (event.value(QStringLiteral("projectId")).toString() == projectId
            && event.value(QStringLiteral("repositoryId")).toString() == repo)
            list.insert(QStringLiteral("entries"), event.value(QStringLiteral("issues")).toArray().toVariantList());
        m_issuesByRepository.insert(repo, list);
        emit issuesChanged();
        return;
    }
    auto& current = m_presentations[projectId];
    const auto message = QStringLiteral("message");
    const bool post = current.value(QStringLiteral("pendingPost")).toMap().value(QStringLiteral("id")).toString()
        == event.value(QStringLiteral("requestId")).toString();
    if (post)
        current.remove(QStringLiteral("pendingPost"));
    if (event.value(QStringLiteral("type")) == QStringLiteral("project.error")) {
        const auto reason = event.value(message).toString();
        if (post && !current.value(message).toString().isEmpty()) {
            current.insert(QStringLiteral("returnedPost"), QVariantMap {
                { QStringLiteral("text"), submitted.value(message) }, { QStringLiteral("reason"), reason } });
        } else {
            if (post)
                current.insert(message, submitted.value(message));
            current.insert(QStringLiteral("failure"), reason);
        }
    } else if (action == QStringLiteral("updateTask")) {
        const auto key = QStringLiteral("note.") + event.value(QStringLiteral("itemId")).toString();
        if (submitted.contains(key) && current.value(key) == submitted.value(key))
            current.remove(key);
    } else if (action == QStringLiteral("createTask") && submitted.contains(QStringLiteral("taskRevision"))
        && current.value(QStringLiteral("taskRevision")).toULongLong() == submitted.value(QStringLiteral("taskRevision")).toULongLong()) {
        for (const auto key : { "taskTitle", "taskDescription", "taskRepositories", "taskIssueRepository" })
            current.remove(QLatin1String(key));
    } else if (action == QStringLiteral("addRepository")) {
        current.remove(QStringLiteral("newRepository"));
    }
    if (projectId == m_selectedId) {
        emit presentationChanged();
        if (post)
            refreshMessages();
    }
}

void ProjectsModel::copyAgentInstructions()
{
    QGuiApplication::clipboard()->setText(QStringLiteral("Read `kodosi skill`, then use `kodosi --json project --project %1 context`. "
                                                         "You can read and post updates, create and pick up tasks, and share results for this work.")
                                              .arg(m_selectedId));
}

void ProjectsModel::applyContent(const QJsonObject& content, bool earlier)
{
    const auto projectId = content.value(QStringLiteral("projectId")).toString();
    if (projectId.isEmpty() || (m_listed && !m_memberships.contains(projectId)))
        return;
    // Only the outstanding earlier page can still return originals for these deletions.
    const auto replacements = QStringLiteral("replacements");
    const auto deletions = content.value(replacements).toArray();
    if (!earlier && !deletions.isEmpty()) {
        for (auto& pending : m_workspace.m_pending) {
            const auto before = pending.context.value(QStringLiteral("before")).toULongLong();
            if (pending.projectId != projectId || !before)
                continue;
            auto held = pending.context.value(replacements).toMap();
            for (const auto& value : deletions) {
                const auto message = value.toObject();
                if (message.value(QStringLiteral("position")).toInteger() < static_cast<qint64>(before))
                    held.insert(message.value(QStringLiteral("id")).toString(), message.toVariantMap());
            }
            pending.context.insert(replacements, held);
        }
    }
    const auto previous = m_memberships[projectId].content;
    auto next = mergedContent(previous, content.toVariantMap(), earlier);
    auto& view = m_presentations[projectId];
    const auto before = view;
    const auto pendingId = view.value(QStringLiteral("pendingPost")).toMap().value(QStringLiteral("id")).toString();
    const bool shown = projectId == m_selectedId && m_workspace.m_desktop.activeView() == DesktopStateModel::Projects;
    const auto cleared = next.value(QStringLiteral("clearedPosition")).toULongLong();
    if (!previous.isEmpty()) {
        if (cleared > previous.value(QStringLiteral("clearedPosition")).toULongLong())
            view.remove(QStringLiteral("unread"));
        const bool following = shown && view.value(QStringLiteral("conversation"), true).toBool()
            && view.value(QStringLiteral("followLatest"), true).toBool();
        if (!earlier && !following) {
            const auto latest = std::max(cleared, lastPosition(previous));
            const auto userId = m_workspace.account().userId();
            const auto messages = content.value(QStringLiteral("messages")).toArray();
            const auto added = std::count_if(messages.cbegin(), messages.cend(), [&](const QJsonValue& value) {
                const auto message = value.toObject();
                const bool own = message.value(QStringLiteral("agent")).toString().isEmpty()
                    && message.value(QStringLiteral("authorId")).toString() == userId;
                return message.value(QStringLiteral("position")).toInteger() > static_cast<qint64>(latest) && !own
                    && !message.value(QStringLiteral("deleted")).toBool();
            });
            if (added > 0)
                view.insert(QStringLiteral("unread"), view.value(QStringLiteral("unread")).toInt() + static_cast<int>(added));
        }
    }
    if (!pendingId.isEmpty()) {
        for (const auto& value : content.value(QStringLiteral("messages")).toArray()) {
            const auto message = value.toObject();
            if (message.value(QStringLiteral("id")).toString() == pendingId && message.value(QStringLiteral("agent")).toString().isEmpty()
                && message.value(QStringLiteral("authorId")).toString() == m_workspace.account().userId()) {
                view.remove(QStringLiteral("pendingPost"));
                m_workspace.m_pending.remove(pendingId);
                m_workspace.notifyBusy();
                break;
            }
        }
    }
    if (!previous.isEmpty()) {
        const auto section = view.value(QStringLiteral("section")).toInt();
        auto fresh = view.value(QStringLiteral("fresh")).toList();
        const auto mark = [&](int changed) {
            if (!(shown && section == changed) && !fresh.contains(changed))
                fresh.append(changed);
        };
        if (previous.value(QStringLiteral("tasks")) != next.value(QStringLiteral("tasks")))
            mark(1);
        if (previous.value(QStringLiteral("repositories")) != next.value(QStringLiteral("repositories")))
            mark(2);
        if (!fresh.isEmpty())
            view.insert(QStringLiteral("fresh"), fresh);
    }
    m_memberships[projectId].content = std::move(next);
    if (projectId == m_selectedId) {
        emit contentChanged();
        refreshMessages();
        if (view != before)
            emit presentationChanged();
    }
    see(projectId, false);
}

void ProjectsModel::seeSection()
{
    if (m_selectedId.isEmpty() || m_workspace.m_desktop.activeView() != DesktopStateModel::Projects)
        return;
    auto& view = m_presentations[m_selectedId];
    auto fresh = view.value(QStringLiteral("fresh")).toList();
    if (fresh.removeAll(view.value(QStringLiteral("section")).toInt()) == 0)
        return;
    view.insert(QStringLiteral("fresh"), fresh);
    emit presentationChanged();
}

void ProjectsModel::reset()
{
    m_projects.clear();
    m_invitations.clear();
    m_selectedId.clear();
    m_sessionIds.clear();
    m_memberships.clear();
    m_presentations.clear();
    clearSelection();
    emit contentChanged();
    emit presentationChanged();
    if (!m_messages.isEmpty()) {
        m_messages.clear();
        emit messagesChanged();
    }
    m_reading.clear();
    m_catalogTruncated = false;
    m_listed = false;
    if (m_workspace.m_desktop.activeView() == DesktopStateModel::Projects)
        m_workspace.m_desktop.setActiveView(DesktopStateModel::Sessions);
    emit catalogChanged();
    emit selectionChanged();
}
}
