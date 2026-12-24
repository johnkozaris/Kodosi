#include "presentation/projects/ProjectsModel.hpp"
#include "presentation/account/AccountModel.hpp"
#include "presentation/WorkbenchModel.hpp"

#include <QDateTime>
#include <QJsonArray>

#include <algorithm>
#include <utility>

using namespace Qt::StringLiterals;

namespace kodosi {
namespace {
const auto position = u"position"_s;
const auto pendingPost = u"pendingPost"_s;
/// Where someone reads in the chat. Without it the chat shows its end.
const auto reading = u"reading"_s;
const auto taskRevision = u"taskRevision"_s;
const auto taskDraft = QStringList { u"taskTitle"_s, u"taskDescription"_s, u"taskRepositories"_s, u"taskIssueRepository"_s };

quint64 number(const QVariant& entry, const QString& field)
{
    return entry.toMap().value(field).toULongLong();
}

bool showsLatest(const QVariantMap& view)
{
    return view.value(u"conversation"_s, true).toBool() && view.value(reading).toMap().isEmpty();
}
}

QVariantMap ProjectsModel::with(const QVariantMap& content, QVariantMap news)
{
    QVariantMap messages;
    for (const auto& message : content.value(u"messages"_s).toList() + news.value(u"messages"_s).toList())
        messages.insert(idOf(message), message);
    for (const auto& message : news.take(u"replacements"_s).toList()) {
        if (messages.contains(idOf(message)))
            messages.insert(idOf(message), message);
    }
    auto ordered = messages.values();
    const auto cleared = number(news, u"clearedPosition"_s);
    ordered.removeIf([cleared](const QVariant& message) { return number(message, position) <= cleared; });
    std::ranges::sort(ordered, {}, [](const QVariant& message) { return number(message, position); });
    news.insert(u"messages"_s, ordered);
    if (content.isEmpty())
        return news;
    const auto hasOlder = u"hasOlder"_s;
    const auto trimmed = u"historyTrimmed"_s;
    news.insert(hasOlder, content.value(hasOlder).toBool() && news.value(hasOlder).toBool());
    news.insert(trimmed, content.value(trimmed).toBool() || news.value(trimmed).toBool());
    return news;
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
        return key != pendingPost && !key.startsWith("task"_L1) && !key.startsWith("note."_L1);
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
void ProjectsModel::post()
{
    auto* words = message();
    if (!words || words->blank() || presentation().contains(pendingPost))
        return;
    setPresentation(u"failure"_s, QString {});
    const auto text = words->lend().trimmed();
    const auto id = askAct({ { u"type"_s, u"post"_s }, { u"text"_s, text } },
        [this, projectId = m_selectedId](const CommandSink::Answer& answer) {
            auto& view = m_presentations[projectId];
            view.remove(pendingPost);
            if (auto* words = m_unsent.value(projectId))
                words->settle(answer.has_value());
            if (!answer)
                view.insert(u"failure"_s, answer.error().message);
            if (projectId == m_selectedId) {
                emit presentationChanged();
                refreshMessages();
            }
        });
    if (id.isEmpty())
        return;
    auto& view = m_presentations[m_selectedId];
    view.remove(reading);
    view.insert(pendingPost, QVariantMap { { u"id"_s, id }, { u"authorId"_s, m_account.userId() },
        { u"authorName"_s, m_account.displayName() }, { u"text"_s, text },
        { u"createdAt"_s, QDateTime::currentDateTimeUtc().toString(Qt::ISODateWithMs) }, { u"pending"_s, true } });
    emit presentationChanged();
    refreshMessages();
    followReading();
}

void ProjectsModel::read(quint64 before)
{
    auto& membership = m_memberships[m_selectedId];
    QVariantMap action { { u"type"_s, u"read"_s } };
    if (before != 0) {
        if (std::exchange(membership.readsEarlier, true))
            return;
        action.insert(u"before"_s, before);
    }
    askAct(action, [this, id = m_selectedId, before](const CommandSink::Answer& answer) {
        if (before != 0)
            m_memberships[id].readsEarlier = false;
        if (answer)
            return;
        m_presentations[id].insert(u"failure"_s, answer.error().message);
        if (id == m_selectedId)
            emit presentationChanged();
    });
}

void ProjectsModel::setPresentation(const QString& key, const QVariant& value)
{
    if (m_selectedId.isEmpty() || presentation().value(key) == value)
        return;
    auto& view = m_presentations[m_selectedId];
    view.insert(key, value);
    const bool reads = key == "conversation"_L1 || key == reading;
    if (taskDraft.contains(key))
        view.insert(taskRevision, view.value(taskRevision).toULongLong() + 1);
    emit presentationChanged();
    if (reads)
        followReading();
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

void ProjectsModel::take(const QVariantMap& news)
{
    const auto projectId = news.value(u"projectId"_s).toString();
    if (projectId.isEmpty() || (m_listed && !m_memberships.contains(projectId)))
        return;
    auto& membership = m_memberships[projectId];
    const auto previous = std::exchange(membership.content, with(membership.content, news));
    const auto& next = membership.content;
    auto& view = m_presentations[projectId];
    const auto before = view;
    if (!previous.isEmpty()) {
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
        const auto posted = std::ranges::any_of(news.value(u"messages"_s).toList(), [&](const QVariant& value) {
            const auto message = value.toMap();
            return idOf(message) == pending && message.value(u"agent"_s).toString().isEmpty()
                && message.value(u"authorId"_s).toString() == m_account.userId();
        });
        // The message is there, so its answer says nothing more.
        if (posted) {
            view.remove(pendingPost);
            m_unsent.value(projectId)->settle(true);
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
}

bool ProjectsModel::onScreen() const
{
    return m_workbench.page() == WorkbenchModel::Projects;
}

void ProjectsModel::followReading()
{
    const auto now = onScreen() && showsLatest(presentation()) ? m_selectedId : QString {};
    if (std::exchange(m_reading, now) != now)
        emit readingChanged();
    seeSection();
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
