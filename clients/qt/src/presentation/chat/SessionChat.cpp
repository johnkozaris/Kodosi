#include "presentation/chat/SessionChat.hpp"
#include "presentation/Pipes.hpp"
#include "presentation/chat/ChatDock.hpp"

#include <QDebug>
#include <QJsonDocument>

#include <algorithm>
#include <utility>

using namespace Qt::StringLiterals;

namespace kodosi {
using namespace chat;

SessionChat::SessionChat(CommandSink& runtime, Pipes& pipes, QString sessionId, QObject* parent)
    : QObject(parent)
    , m_runtime(runtime)
    , m_pipes(&pipes)
    , m_sessionId(std::move(sessionId))
    , m_unsent(runtime)
{
    connect(&m_unsent, &UnsentWords::changed, this, &SessionChat::draftChanged);
    connect(&m_attachments, &DraftAttachments::changed, this, &SessionChat::draftChanged);
    connect(this, &SessionChat::asksChanged, this, &SessionChat::picksChanged);
    connect(&m_attachments, &DraftAttachments::refused, this, &SessionChat::refuse);
}

SessionChat::~SessionChat()
{
    if (m_pipes && !m_pipe.isEmpty())
        m_pipes->close(m_pipe);
}

QString SessionChat::state() const
{
    return m_chat ? m_chat->state : u"away"_s;
}

bool SessionChat::working() const
{
    const auto now = state();
    return now == "working"_L1 || now == "asking"_L1;
}

bool SessionChat::canWrite() const
{
    return m_linked && state() != "away"_L1;
}

bool SessionChat::canCompose() const
{
    return state() != "away"_L1;
}

void SessionChat::watch(bool shown)
{
    ++m_watchers;
    if (shown && ++m_visible == 1) {
        if (m_needsShape)
            shape();
        else
            flushText();
    }
    openIfNeeded();
}

void SessionChat::openIfNeeded()
{
    if (!watched() || !m_pipe.isEmpty() || !m_pipes)
        return;
    m_pipe = m_pipes->openChat(m_sessionId);
}

void SessionChat::unwatch(bool shown)
{
    if (m_watchers == 0)
        return;
    if (shown)
        --m_visible;
    --m_watchers;
    closeIfIdle();
}

void SessionChat::closeIfIdle()
{
    if (watched() || sending())
        return;
    if (m_pipes && !m_pipe.isEmpty())
        m_pipes->close(m_pipe);
    m_pipe.clear();
    setLinked(false);
    QMetaObject::invokeMethod(this, &SessionChat::releaseIdleHistory, Qt::QueuedConnection);
}

void SessionChat::releaseIdleHistory()
{
    if (watched() || sending() || !m_chat)
        return;
    m_chat.reset();
    m_needsShape = false;
    m_thread.setValues({});
    m_thread.retain({});
    m_written.clear();
    m_rows.clear();
    m_ask.clear();
    m_facts.clear();
    for (auto* list : { &m_queued, &m_album, &m_tasks, &m_helpers, &m_commands, &m_settings, &m_peers })
        list->clear();
    m_empty = false;
    emit threadChanged();
}

void SessionChat::unqueue(const QString& id)
{
    request({ { u"do"_s, u"unqueue"_s }, { u"id"_s, id } });
}

bool SessionChat::handOff(const QString& sessionId)
{
    if (!canWrite() || !std::ranges::any_of(m_chat->peers, [&sessionId](const QJsonValue& peer) {
            return text(peer.toObject(), "terminal") == sessionId;
        }))
        return false;
    return request({ { u"do"_s, u"handOff"_s },
        { u"destination"_s, m_chat->destination }, { u"terminal"_s, sessionId } });
}

void SessionChat::stop()
{
    if (canWrite() && working())
        request({ { u"do"_s, u"stop"_s }, { u"destination"_s, m_chat->destination },
            { u"revision"_s, m_chat->revision } });
}

void SessionChat::askSettings()
{
    if (canWrite())
        request({ { u"do"_s, u"settings"_s }, { u"destination"_s, m_chat->destination } });
}

void SessionChat::set(const QString& key, const QString& value)
{
    if (!canWrite())
        return;
    for (qsizetype index = 0; index < m_chat->settings.size(); ++index) {
        auto setting = m_chat->settings.at(index).toObject();
        if (text(setting, "key") != key || setting.value(u"locked"_s).toBool())
            continue;
        if (!request({ { u"do"_s, u"set"_s }, { u"destination"_s, m_chat->destination },
                { u"key"_s, key }, { u"value"_s, value } }))
            return;
        setting.insert(u"value"_s, value);
        setting.remove(u"refusal"_s);
        m_chat->settings.replace(index, setting);
        shape();
        return;
    }
}

bool SessionChat::request(const QJsonObject& request)
{
    if (!m_pipes || m_pipe.isEmpty())
        return false;
    if (m_pipes->sendFrame(m_pipe, QJsonDocument(request).toJson(QJsonDocument::Compact)))
        return true;
    setLinked(false);
    return false;
}

void SessionChat::pipeOpened()
{
    setLinked(false);
}

void SessionChat::lose(const QString& reason)
{
    m_failure = reason;
    setLinked(false);
    emit stateChanged();
}

void SessionChat::pipeClosed()
{
    m_pipe.clear();
    setLinked(false);
}

void SessionChat::setLinked(bool linked)
{
    if (m_linked == linked)
        return;
    m_linked = linked;
    emit stateChanged();
}

void SessionChat::renew()
{
    if (!m_pipes || m_pipe.isEmpty())
        return;
    setLinked(false);
    m_pipes->renew(m_pipe);
}

void SessionChat::retire()
{
    m_pipes.clear();
    pipeClosed();
    deleteLater();
}

/// The host and this app do not understand each other. Only the whole conversation helps.
void SessionChat::unreadable()
{
    qWarning().noquote() << "A chat frame could not be read";
    if (m_linked)
        renew();
}

void SessionChat::receive(const QByteArray& frame)
{
    const auto value = QJsonDocument::fromJson(frame).object();
    if (value.contains(u"answerRejected"_s)) {
        const auto id = text(value, "answerRejected");
        const auto reply = std::ranges::find_if(m_replies, [&id](const Reply& entry) { return text(entry.question, "id") == id; });
        if (!m_linked || reply == m_replies.end() || reply->state != Reply::State::Sent)
            return;
        reply->state = Reply::State::Unconfirmed;
        refreshQuestion();
        return;
    }
    if (value.contains(u"draft"_s)) {
        m_keptDraft = value.value(u"draft"_s).toObject();
        return;
    }
    if (value.contains(u"snapshot"_s)) {
        auto chat = ChatSnapshot::read(value.value(u"snapshot"_s).toObject());
        if (!chat)
            return unreadable();
        m_chat = std::move(chat);
        place();
        followDraft();
        reconcileReplies(true);
        m_failure.clear();
        m_linked = true;
        shape();
        emit threadChanged();
        emit stateChanged();
        emit renewed();
        return;
    }
    const auto update = value.value(u"update"_s).toObject();
    const auto revision = update.value(u"revision"_s).toInteger(-1);
    if (revision < 0 || !update.value(u"changes"_s).isArray())
        return unreadable();
    if (!m_linked || !m_chat || revision <= m_chat->revision)
        return;
    if (revision != m_chat->revision + 1)
        return renew();
    const bool onlyWords = grows(update);
    const auto state = m_chat->state;
    const auto asks = m_chat->asks;
    const auto destination = m_chat->destination;
    const auto folder = text(m_chat->facts, "folder");
    if (!m_chat->take(update))
        return unreadable();
    if (onlyWords) {
        if (m_visible)
            flushText();
        return;
    }
    place();
    followDraft();
    if (asks != m_chat->asks || destination != m_chat->destination)
        reconcileReplies(false);
    else if (folder != text(m_chat->facts, "folder") && asking())
        refreshQuestion();
    if (m_destination != m_chat->destination)
        shape();
    else
        shapeSoon();
    if (state != m_chat->state)
        emit stateChanged();
}

bool SessionChat::grows(const QJsonObject& update)
{
    const auto changes = update.value(u"changes"_s).toArray();
    const bool words = !update.contains(u"outline"_s) && std::ranges::all_of(changes, [this](const QJsonValue& value) {
        const auto change = value.toObject();
        const auto kind = text(change, "change");
        return (kind == "text"_L1 || kind == "toolText"_L1) && (m_needsShape || m_written.contains(text(change, "id")));
    });
    for (const auto& change : changes) {
        if (words && !m_needsShape)
            m_written[text(change.toObject(), "id")].pending = true;
    }
    return words;
}

void SessionChat::flushText()
{
    for (auto [id, written] : m_written.asKeyValueRange()) {
        const auto* item = std::exchange(written.pending, false) ? m_chat->lastItem(id) : nullptr;
        if (!item)
            continue;
        auto line = m_thread.value(written.line).toMap();
        if (written.entry >= 0) {
            auto entries = line.value(u"railEntries"_s).toList();
            entries[written.entry] = chatStep(*item, m_thread);
            line.insert(u"railEntries"_s, entries);
        } else {
            line.insert(u"text"_s, wordsOf(*item));
            if (written.prose)
                m_thread.show(id, wordsOf(*item));
        }
        m_thread.setValue(written.line, line);
    }
}

void SessionChat::showFiles(const QStringList& paths)
{
    if (std::exchange(m_shownFiles, paths) == paths || !m_chat)
        return;
    place();
    if (asking())
        refreshQuestion();
    shape();
}

void SessionChat::place()
{
    m_thread.setPlace(text(m_chat->facts, "folder"), m_shownFiles);
}

template <typename Value>
void SessionChat::show(Value& shown, Value next, void (SessionChat::*changed)())
{
    if (shown == next)
        return;
    shown = std::move(next);
    emit(this->*changed)();
}

/// The page is made once for all updates that came together. In a long conversation that takes a while.
void SessionChat::shapeSoon()
{
    if (std::exchange(m_needsShape, true))
        return;
    QMetaObject::invokeMethod(this, [this] {
        if (m_needsShape)
            shape();
    }, Qt::QueuedConnection);
}

void SessionChat::shape()
{
    if (m_destination != m_chat->destination) {
        m_destination = m_chat->destination;
        m_reading.clear();
        m_thread.closeAllBut({});
        emit conversationChanged();
    }
    m_needsShape = m_visible == 0;
    if (m_needsShape)
        return;
    ChatPage page(*m_chat, m_thread, m_rows);
    if (!m_ask.isEmpty())
        page.kept.insert(m_ask.value(u"id"_s).toString() + u".ask"_s);
    m_written = std::move(page.written);
    m_thread.closeAllBut(page.expandable);
    m_thread.setValues(page.lines);
    m_thread.retain(page.kept);
    const bool unfinished
        = std::ranges::any_of(m_chat->tasks, [](const QJsonValue& task) { return text(task.toObject(), "state") != "done"_L1; });
    show(m_peers, dock::entries(m_chat->peers, { { u"place"_s, QString {} } }), &SessionChat::peersChanged);
    show(m_empty, page.lines.isEmpty() && !working(), &SessionChat::threadChanged);
    show(m_queued, page.queued, &SessionChat::queuedChanged);
    show(m_album, page.album.pictures, &SessionChat::albumChanged);
    show(m_helpers, page.helpers, &SessionChat::helpersChanged);
    show(m_tasks, unfinished ? m_chat->tasks.toVariantList() : QVariantList {}, &SessionChat::tasksChanged);
    show(m_facts, dock::facts(m_chat->facts), &SessionChat::factsChanged);
    show(m_commands,
        dock::entries(m_chat->commands,
            { { u"description"_s, QString {} }, { u"origin"_s, QString {} }, { u"hint"_s, QString {} }, { u"opens"_s, QString {} },
                { u"terminal"_s, false } }),
        &SessionChat::commandsChanged);
    show(m_settings,
        dock::entries(m_chat->settings, { { u"description"_s, QString {} }, { u"refusal"_s, QString {} }, { u"options"_s, QVariantList {} } }),
        &SessionChat::settingsChanged);
}

}
