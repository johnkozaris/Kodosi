#include "presentation/ProjectsModel.hpp"
#include "presentation/AccountModel.hpp"
#include "presentation/DesktopStateModel.hpp"
#include "presentation/SessionCatalogModel.hpp"

#include <QClipboard>
#include <QDateTime>
#include <QGuiApplication>
#include <QJsonArray>
#include <QSet>
#include <algorithm>
#include <utility>

using namespace Qt::StringLiterals;

namespace kodosi {
namespace {
const auto sequence = u"sequence"_s;
const auto position = u"position"_s;
const auto clearedPosition = u"clearedPosition"_s;
const auto replacements = u"replacements"_s;
const auto pendingPost = u"pendingPost"_s;
const auto returnedPost = u"returnedPost"_s;
const auto draftMessage = u"message"_s;
const auto taskRevision = u"taskRevision"_s;
const auto taskDraft = QStringList { u"taskTitle"_s, u"taskDescription"_s, u"taskRepositories"_s, u"taskIssueRepository"_s };

QString idOf(const QVariant& entry)
{
    return entry.toMap().value(u"id"_s).toString();
}

quint64 number(const QVariant& entry, const QString& field)
{
    return entry.toMap().value(field).toULongLong();
}

QString kindOf(const QJsonObject& fields)
{
    return fields["action"_L1]["type"_L1].toString();
}

QVariantMap mergedContent(const QVariantMap& previous, QVariantMap next, bool earlier)
{
    const auto current = number(previous, sequence);
    const auto incoming = number(next, sequence);
    if (!previous.isEmpty() && (incoming < current || (earlier && incoming == current))) {
        // A history page includes repositories as of its read. Prefer live data at the same sequence.
        next.insert(u"repositories"_s, previous.value(u"repositories"_s));
        next.insert(sequence, current);
    }
    const auto cleared = std::max(number(previous, clearedPosition), number(next, clearedPosition));
    const auto hasOlder = u"hasOlder"_s;
    if (previous.contains(hasOlder))
        next.insert(hasOlder, previous.value(hasOlder).toBool() && next.value(hasOlder).toBool());
    if (previous.value(u"historyTrimmed"_s).toBool())
        next.insert(u"historyTrimmed"_s, true);
    const auto deleted = [](const QVariant& message) { return message.toMap().value(u"deleted"_s).toBool(); };
    QVariantMap messages;
    for (const auto& message : previous.value(u"messages"_s).toList())
        messages.insert(idOf(message), message);
    for (const auto& message : next.value(u"messages"_s).toList()) {
        const auto known = messages.constFind(idOf(message));
        if (deleted(message) || known == messages.cend() || (!earlier && !deleted(*known)))
            messages.insert(idOf(message), message);
    }
    for (const auto& message : next.take(replacements).toList()) {
        if (messages.contains(idOf(message)))
            messages.insert(idOf(message), message);
    }
    auto ordered = messages.values();
    ordered.removeIf([cleared](const QVariant& message) { return number(message, position) <= cleared; });
    std::ranges::sort(ordered, {}, [](const QVariant& message) { return number(message, position); });
    next.insert(u"messages"_s, ordered);
    next.insert(clearedPosition, cleared);
    QVariantMap tasks;
    for (const auto& task : previous.value(u"tasks"_s).toList() + next.take(u"tasks"_s).toList()) {
        if (number(tasks.value(idOf(task)), u"version"_s) <= number(task, u"version"_s))
            tasks.insert(idOf(task), task);
    }
    next.insert(u"tasks"_s, tasks.values());
    return next;
}

quint64 lastPosition(const QVariantMap& content)
{
    const auto messages = content.value(u"messages"_s).toList();
    return messages.isEmpty() ? 0 : number(messages.last(), position);
}
}

ProjectsModel::ProjectsModel(
    CommandSink& commands, SessionCatalogModel& sessions, DesktopStateModel& desktop, AccountModel& account)
    : isFront([] { return QGuiApplication::applicationState() == Qt::ApplicationActive; })
    , m_commands(commands)
    , m_sessions(sessions)
    , m_desktop(desktop)
    , m_account(account)
{
    commands.hear("projects.snapshot"_L1, this, [this](const QJsonObject& event) { applyCatalog(event); });
    commands.hear("project.snapshot"_L1, this,
        [this](const QJsonObject& event) { applyContent(event["content"_L1].toObject().toVariantMap(), false); });
    commands.hear("project.show"_L1, this, [this](const QJsonObject& event) {
        if (const auto id = event["projectId"_L1].toString(); !id.isEmpty()) {
            m_desktop.answerShowRequest();
            show(id);
        }
    });
    connect(&sessions, &SessionCatalogModel::authorityStateChanged, this, &ProjectsModel::refreshSessions);
    connect(&sessions, &SessionCatalogModel::authoritativeSnapshotApplied, this, &ProjectsModel::refreshSessions);
    connect(&desktop, &DesktopStateModel::activeViewChanged, this, &ProjectsModel::readWatched, Qt::QueuedConnection);
    connect(qGuiApp, &QGuiApplication::applicationStateChanged, this, &ProjectsModel::readWatched);
}

bool ProjectsModel::validName(const QString& name)
{
    const auto shown = name.trimmed();
    return !shown.isEmpty() && shown.toUtf8().size() <= 128 && !shown.contains(QChar::Null);
}

bool ProjectsModel::busy() const
{
    return m_commands.asks(this, [](const QString&, const QJsonObject& fields) { return kindOf(fields) != "issues"_L1; });
}

QString ProjectsModel::ask(QLatin1StringView type, QJsonObject fields, CommandSink::Answered answered)
{
    const auto id = m_commands.ask(type, std::move(fields), this, [this, answered = std::move(answered)](const CommandSink::Answer& answer) {
        emit busyChanged();
        answered(answer);
    });
    emit asked();
    emit busyChanged();
    return id;
}

QStringList ProjectsModel::unreadProjects() const
{
    QStringList unread;
    for (const auto& project : m_projects) {
        if (project.toMap().value(u"unread"_s).toBool())
            unread.append(idOf(project));
    }
    return unread;
}

void ProjectsModel::applyCatalog(const QJsonObject& event)
{
    m_projects = event["projects"_L1].toArray().toVariantList();
    m_invitations = event["invitations"_L1].toArray().toVariantList();
    const bool truncated = event["projectsTruncated"_L1].toBool();
    m_catalogTruncated = truncated || event["invitationsTruncated"_L1].toBool();
    m_listed = true;
    QSet<QString> present;
    for (const auto& project : std::as_const(m_projects)) {
        present.insert(idOf(project));
        m_memberships.tryEmplace(idOf(project));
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
    m_commands.forget(this, [&id](const QString&, const QJsonObject& fields) {
        const auto kind = kindOf(fields);
        return fields["projectId"_L1] == id && (kind == "read"_L1 || kind == "issues"_L1);
    });
    emit busyChanged();
    auto view = m_presentations.take(id);
    view.removeIf([](QVariantMap::iterator entry) {
        const auto& key = entry.key();
        return key != draftMessage && key != pendingPost && key != returnedPost && !key.startsWith("task"_L1)
            && !key.startsWith("note."_L1);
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
    m_commands.forget(this, "repositories.list"_L1);
    m_repositoryChoices.clear();
    emit repositoryChoicesChanged();
}

void ProjectsModel::show(const QString& id)
{
    m_desktop.setActiveView(DesktopStateModel::Projects);
    open(id);
}

void ProjectsModel::open(const QString& id)
{
    const bool changed = m_selectedId != id;
    m_selectedId = id;
    if (changed) {
        clearSelection();
        const auto project = std::ranges::find(m_projects, id, idOf);
        if (project != m_projects.end())
            m_selected = project->toMap();
        refreshMessages();
    }
    m_sessionIds.clear();
    refreshSessions();
    emit presentationChanged();
    if (changed)
        emit contentChanged();
    emit selectionChanged();
    readWatched();
    m_commands.forget(this, [&id](const QString& type, const QJsonObject& fields) {
        return type == "project.open"_L1 || (kindOf(fields) == "issues"_L1 && fields["projectId"_L1] != id);
    });
    emit busyChanged();
    if (id.isEmpty()) {
        if (m_desktop.activeView() == DesktopStateModel::Projects)
            m_desktop.setActiveView(DesktopStateModel::Sessions);
        return;
    }
    ask("project.open"_L1, { { u"projectId"_s, id } }, [this, id](const CommandSink::Answer& answer) {
        if (answer) {
            // A project opened directly can be outside the visible portion of a truncated list.
            m_memberships.tryEmplace(id);
            m_selected = answer->value("project"_L1).toObject().toVariantMap();
            m_members = answer->value("members"_L1).toArray().toVariantList();
            emit selectionChanged();
            act({ { u"type"_s, u"read"_s } });
        } else if (!answer.error().unknown()) {
            m_commands.report(answer.error());
            open({});
        }
    });
}

void ProjectsModel::refreshSessions()
{
    QStringList ids;
    if (!m_selectedId.isEmpty() && m_sessions.hasAuthoritativeSnapshot()) {
        for (const auto& session : m_sessions.all()) {
            if (session.projectId == m_selectedId && !session.closing())
                ids.append(session.id);
        }
    }
    if (std::exchange(m_sessionIds, ids) != ids)
        emit selectionChanged();
}

void ProjectsModel::create(const QString& name)
{
    if (!validName(name))
        return m_commands.report(tr("Use a name of 1 to 128 UTF-8 bytes."));
    ask("project.create"_L1, { { u"name"_s, name.trimmed() } }, [this](const CommandSink::Answer& answer) {
        if (!answer)
            return m_commands.report(answer.error());
        // A project has the id of the request that made it.
        const auto id = answer->value("requestId"_L1).toString();
        show(id);
        emit created(id);
    });
}

void ProjectsModel::change(QLatin1StringView type, QJsonObject fields, std::function<void(const QString& projectId)> done)
{
    if (m_selectedId.isEmpty())
        return;
    fields.insert("projectId"_L1, m_selectedId);
    ask(type, std::move(fields), [this, id = m_selectedId, done = std::move(done)](const CommandSink::Answer& answer) {
        if (!answer)
            m_commands.report(answer.error());
        else if (done)
            done(id);
    });
}

void ProjectsModel::rename(const QString& name)
{
    if (!validName(name))
        return m_commands.report(tr("Use a name of 1 to 128 UTF-8 bytes."));
    change("project.rename"_L1, { { u"name"_s, name.trimmed() } });
}

void ProjectsModel::remove()
{
    change("project.delete"_L1, {}, [this](const QString& id) { retire(id); });
}

void ProjectsModel::leave()
{
    change("project.leave"_L1, {}, [this](const QString& id) { retire(id); });
}

void ProjectsModel::invite(const QString& userId)
{
    change("project.invite"_L1, { { u"userId"_s, userId } });
}

void ProjectsModel::removeMember(const QString& userId)
{
    change("project.removeMember"_L1, { { u"userId"_s, userId } });
}

void ProjectsModel::acceptInvitation(const QString& id)
{
    const auto invitation = std::ranges::find(m_invitations, id, idOf);
    const auto projectId = invitation == m_invitations.end() ? QString {} : invitation->toMap().value(u"projectId"_s).toString();
    ask("project.invitation.accept"_L1, { { u"invitationId"_s, id } }, [this, projectId](const CommandSink::Answer& answer) {
        if (!answer)
            m_commands.report(answer.error());
        else if (!projectId.isEmpty())
            show(projectId);
    });
}

void ProjectsModel::declineInvitation(const QString& id)
{
    ask("project.invitation.reject"_L1, { { u"invitationId"_s, id } }, [this](const CommandSink::Answer& answer) {
        if (!answer)
            m_commands.report(answer.error());
    });
}

void ProjectsModel::markUnread(const QString& projectId, bool unread)
{
    if (!unread && m_presentations[projectId].remove(u"unread"_s) > 0 && projectId == m_selectedId)
        emit presentationChanged();
    m_commands.perform("project.unread"_L1, { { u"projectId"_s, projectId }, { u"unread"_s, unread } });
}

void ProjectsModel::copyAgentInstructions()
{
    QGuiApplication::clipboard()->setText(u"Read `kodosi skill`, then use `kodosi --json project --project %1 context`. "
                                          "You can read and post updates, create and pick up tasks, and share results for this work."_s
                                              .arg(m_selectedId));
}

void ProjectsModel::act(const QVariantMap& action)
{
    if (m_selectedId.isEmpty())
        return;
    const auto kind = action.value(u"type"_s).toString();
    if (kind == "issues"_L1)
        return loadIssues(action.value(u"repositoryId"_s).toString());
    if (kind == "post"_L1)
        return post(action.value(u"text"_s).toString());
    setPresentation(u"failure"_s, QString {});
    if (kind == "read"_L1)
        return read(number(action, u"before"_s));
    submit(action, [action, kind](QVariantMap& view) {
        const auto note = u"note."_s + action.value(u"taskId"_s).toString();
        if (kind == "updateTask"_L1 && action.contains(u"note"_s) && view.value(note) == action.value(u"note"_s))
            view.remove(note);
        else if (kind == "addRepository"_L1)
            view.remove(u"newRepository"_s);
    });
}

void ProjectsModel::submitTask(const QVariantMap& action)
{
    if (m_selectedId.isEmpty())
        return;
    setPresentation(u"failure"_s, QString {});
    submit(action, [revision = presentation().value(taskRevision)](QVariantMap& view) {
        if (view.value(taskRevision) != revision)
            return;
        for (const auto& field : taskDraft)
            view.remove(field);
    });
}

QString ProjectsModel::askAct(const QVariantMap& action, CommandSink::Answered answered)
{
    return ask("project.act"_L1, { { u"projectId"_s, m_selectedId }, { u"action"_s, QJsonObject::fromVariantMap(action) } },
        std::move(answered));
}

void ProjectsModel::submit(const QVariantMap& action, std::function<void(QVariantMap& view)> done)
{
    askAct(action, [this, id = m_selectedId, done = std::move(done)](const CommandSink::Answer& answer) {
        auto& view = m_presentations[id];
        if (answer)
            done(view);
        else
            view.insert(u"failure"_s, answer.error().message);
        if (id == m_selectedId)
            emit presentationChanged();
    });
}

// The message stays on the screen until the runtime says that it is posted, and what the person types meanwhile is the next one.
void ProjectsModel::post(const QString& text)
{
    const auto draft = presentation().value(draftMessage).toString();
    if (text.trimmed().isEmpty() || presentation().contains(pendingPost) || presentation().contains(returnedPost))
        return;
    setPresentation(u"failure"_s, QString {});
    const auto id = askAct({ { u"type"_s, u"post"_s }, { u"text"_s, text } },
        [this, projectId = m_selectedId, draft](const CommandSink::Answer& answer) {
            auto& view = m_presentations[projectId];
            const bool shown = view.remove(pendingPost) > 0;
            if (!answer && shown && !view.value(draftMessage).toString().isEmpty()) {
                view.insert(returnedPost, QVariantMap { { u"text"_s, draft }, { u"reason"_s, answer.error().message } });
            } else if (!answer) {
                if (shown)
                    view.insert(draftMessage, draft);
                view.insert(u"failure"_s, answer.error().message);
            }
            if (projectId == m_selectedId) {
                emit presentationChanged();
                refreshMessages();
            }
        });
    if (id.isEmpty())
        return;
    auto& view = m_presentations[m_selectedId];
    view.remove(draftMessage);
    view.remove(u"unread"_s);
    view.insert(u"followLatest"_s, true);
    view.insert(pendingPost, QVariantMap { { u"id"_s, id }, { u"authorId"_s, m_account.userId() },
        { u"authorName"_s, m_account.displayName() }, { u"text"_s, text },
        { u"createdAt"_s, QDateTime::currentDateTimeUtc().toString(Qt::ISODateWithMs) }, { u"pending"_s, true } });
    emit presentationChanged();
    refreshMessages();
    readWatched();
}

void ProjectsModel::resolvePost(bool restore)
{
    auto& view = m_presentations[m_selectedId];
    const auto returned = view.take(returnedPost).toMap();
    if (returned.isEmpty())
        return;
    if (restore) {
        const auto draft = view.value(draftMessage).toString();
        const auto original = returned.value(u"text"_s).toString();
        view.insert(draftMessage, draft.isEmpty() ? original : original + u'\n' + draft);
    }
    emit presentationChanged();
}

void ProjectsModel::read(quint64 before)
{
    auto& membership = m_memberships[m_selectedId];
    QVariantMap action { { u"type"_s, u"read"_s } };
    if (before != 0) {
        if (membership.earlier)
            return;
        membership.earlier.emplace(before, QVariantMap {});
        action.insert(u"before"_s, before);
    }
    askAct(action, [this, id = m_selectedId, before](const CommandSink::Answer& answer) {
        auto& membership = m_memberships[id];
        const auto earlier = before != 0 ? std::exchange(membership.earlier, {}) : std::nullopt;
        if (!answer) {
            m_presentations[id].insert(u"failure"_s, answer.error().message);
            if (id == m_selectedId)
                emit presentationChanged();
            return;
        }
        auto content = answer->value("content"_L1).toObject().toVariantMap();
        if (earlier)
            content.insert(replacements, content.value(replacements).toList() + earlier->replacements.values());
        applyContent(content, true);
    });
}

void ProjectsModel::loadIssues(const QString& repository)
{
    if (repository.isEmpty() || m_issuesByRepository.value(repository).toMap().value(u"loading"_s).toBool())
        return;
    const auto show = [this, repository](const QVariantMap& list) {
        m_issuesByRepository.insert(repository, list);
        emit issuesChanged();
    };
    show({ { u"loading"_s, true } });
    askAct({ { u"type"_s, u"issues"_s }, { u"repositoryId"_s, repository } }, [show](const CommandSink::Answer& answer) {
        if (answer)
            show({ { u"entries"_s, answer->value("issues"_L1).toArray().toVariantList() } });
        else
            show({ { u"failure"_s, answer.error().message } });
    });
}

void ProjectsModel::listRepositories()
{
    if (m_selectedId.isEmpty())
        return;
    const auto show = [this](const QVariantMap& choices) {
        m_repositoryChoices = choices;
        emit repositoryChoicesChanged();
    };
    m_commands.forget(this, "repositories.list"_L1);
    show({ { u"loading"_s, true } });
    m_commands.ask("repositories.list"_L1, { { u"projectId"_s, m_selectedId } }, this, [show](const CommandSink::Answer& answer) {
        show(answer ? answer->value("repositories"_L1).toObject().toVariantMap()
                    : QVariantMap { { u"failure"_s, answer.error().message } });
    });
}

void ProjectsModel::setPresentation(const QString& key, const QVariant& value)
{
    if (m_selectedId.isEmpty() || presentation().value(key) == value)
        return;
    auto& view = m_presentations[m_selectedId];
    view.insert(key, value);
    const bool reads = key == "conversation"_L1 || key == "followLatest"_L1;
    if (taskDraft.contains(key))
        view.insert(taskRevision, view.value(taskRevision).toULongLong() + 1);
    if (reads && value.toBool())
        view.remove(u"unread"_s);
    emit presentationChanged();
    if (reads)
        readWatched();
    if (key == "section"_L1)
        seeSection();
}

void ProjectsModel::followTerminal(const QString& replaced, const QString& id)
{
    const auto terminal = u"terminal"_s;
    for (auto& view : m_presentations) {
        if (view.value(terminal).toString() == replaced)
            view.insert(terminal, id);
    }
    emit presentationChanged();
}

void ProjectsModel::refreshMessages()
{
    auto messages = content().value(u"messages"_s).toList();
    if (const auto pending = presentation().value(pendingPost); pending.isValid())
        messages.append(pending);
    if (messages != m_messages) {
        m_messages = std::move(messages);
        emit messagesChanged();
    }
}

void ProjectsModel::applyContent(const QVariantMap& content, bool earlier)
{
    const auto projectId = content.value(u"projectId"_s).toString();
    if (projectId.isEmpty() || (m_listed && !m_memberships.contains(projectId)))
        return;
    auto& membership = m_memberships[projectId];
    // Only the outstanding earlier page can still return originals for these deletions.
    if (!earlier && membership.earlier) {
        for (const auto& message : content.value(replacements).toList()) {
            if (number(message, position) < membership.earlier->before)
                membership.earlier->replacements.insert(idOf(message), message);
        }
    }
    const auto previous = std::exchange(membership.content, mergedContent(membership.content, content, earlier));
    const auto& next = membership.content;
    auto& view = m_presentations[projectId];
    const auto before = view;
    if (!previous.isEmpty()) {
        if (number(next, clearedPosition) > number(previous, clearedPosition))
            view.remove(u"unread"_s);
        const bool following = projectId == m_selectedId && onScreen() && view.value(u"conversation"_s, true).toBool()
            && view.value(u"followLatest"_s, true).toBool();
        if (!earlier && !following)
            countUnread(view, previous, content);
        auto fresh = view.value(u"fresh"_s).toList();
        const auto mark = [&](const QString& field, int section) {
            const bool shown = projectId == m_selectedId && onScreen() && view.value(u"section"_s).toInt() == section;
            if (previous.value(field) != next.value(field) && !shown && !fresh.contains(section))
                fresh.append(section);
        };
        mark(u"tasks"_s, 1);
        mark(u"repositories"_s, 2);
        if (!fresh.isEmpty())
            view.insert(u"fresh"_s, fresh);
    }
    if (const auto pending = idOf(view.value(pendingPost)); !pending.isEmpty()) {
        const auto posted = std::ranges::any_of(content.value(u"messages"_s).toList(), [&](const QVariant& value) {
            const auto message = value.toMap();
            return idOf(message) == pending && message.value(u"agent"_s).toString().isEmpty()
                && message.value(u"authorId"_s).toString() == m_account.userId();
        });
        // The message is there, so its answer says nothing more.
        if (posted) {
            view.remove(pendingPost);
            m_commands.forget(this, [&pending](const QString&, const QJsonObject& fields) { return fields["requestId"_L1] == pending; });
            emit busyChanged();
        }
    }
    if (projectId == m_selectedId) {
        const bool viewChanged = view != before;
        emit contentChanged();
        refreshMessages();
        if (viewChanged)
            emit presentationChanged();
    }
    see(projectId, false);
}

void ProjectsModel::countUnread(QVariantMap& view, const QVariantMap& previous, const QVariantMap& content) const
{
    const auto latest = std::max(number(m_memberships.value(content.value(u"projectId"_s).toString()).content, clearedPosition),
        lastPosition(previous));
    const auto added = std::ranges::count_if(content.value(u"messages"_s).toList(), [&](const QVariant& value) {
        const auto message = value.toMap();
        const bool own = message.value(u"agent"_s).toString().isEmpty() && message.value(u"authorId"_s).toString() == m_account.userId();
        return number(message, position) > latest && !own && !message.value(u"deleted"_s).toBool();
    });
    if (added > 0)
        view.insert(u"unread"_s, view.value(u"unread"_s).toInt() + static_cast<int>(added));
}

bool ProjectsModel::onScreen() const
{
    return m_desktop.activeView() == DesktopStateModel::Projects;
}

bool ProjectsModel::watching(const QString& projectId) const
{
    const auto view = m_presentations.value(projectId);
    return !projectId.isEmpty() && projectId == m_selectedId && onScreen() && view.value(u"conversation"_s, true).toBool()
        && view.value(u"followLatest"_s, true).toBool() && isFront();
}

void ProjectsModel::readWatched()
{
    const auto before = std::exchange(m_reading, watching(m_selectedId) ? m_selectedId : QString {});
    see(m_selectedId, m_reading != before);
    seeSection();
}

void ProjectsModel::see(const QString& projectId, bool startedReading)
{
    const auto membership = m_memberships.find(projectId);
    if (!watching(projectId) || membership == m_memberships.end())
        return;
    const auto latest = lastPosition(membership->content);
    if (latest <= membership->seen && !(startedReading && unreadProjects().contains(projectId)))
        return;
    if (m_commands.perform("project.seen"_L1,
            { { u"projectId"_s, projectId }, { u"position"_s, static_cast<qint64>(latest) }, { u"looking"_s, startedReading } }))
        membership->seen = latest;
}

void ProjectsModel::seeSection()
{
    if (m_selectedId.isEmpty() || !onScreen())
        return;
    auto& view = m_presentations[m_selectedId];
    auto fresh = view.value(u"fresh"_s).toList();
    if (fresh.removeAll(view.value(u"section"_s).toInt()) == 0)
        return;
    view.insert(u"fresh"_s, fresh);
    emit presentationChanged();
}

void ProjectsModel::reset()
{
    m_projects.clear();
    m_invitations.clear();
    m_catalogTruncated = false;
    m_listed = false;
    m_selectedId.clear();
    m_sessionIds.clear();
    m_memberships.clear();
    m_presentations.clear();
    m_reading.clear();
    clearSelection();
    refreshMessages();
    if (onScreen())
        m_desktop.setActiveView(DesktopStateModel::Sessions);
    emit contentChanged();
    emit presentationChanged();
    emit catalogChanged();
    emit selectionChanged();
}
}
