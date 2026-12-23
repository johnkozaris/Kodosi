#include "presentation/ProjectsModel.hpp"
#include "presentation/AccountModel.hpp"
#include "presentation/DesktopStateModel.hpp"

#include <QDateTime>
#include <QJsonArray>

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

quint64 number(const QVariant& entry, const QString& field)
{
    return entry.toMap().value(field).toULongLong();
}

quint64 lastPosition(const QVariantMap& content)
{
    const auto messages = content.value(u"messages"_s).toList();
    return messages.isEmpty() ? 0 : number(messages.last(), position);
}
}

QVariantMap ProjectsModel::merged(const QVariantMap& previous, QVariantMap next, bool earlier)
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
    const auto previous = std::exchange(membership.content, merged(membership.content, content, earlier));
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
}
