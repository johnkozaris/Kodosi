#include "presentation/chat/SessionChat.hpp"
#include "presentation/chat/ChatItem.hpp"
#include "presentation/CanvasDocuments.hpp"
#include "presentation/chat/ChatWords.hpp"
#include "presentation/SessionCatalogModel.hpp"

#include <QClipboard>
#include <QCoreApplication>
#include <QDebug>
#include <QFile>
#include <QGuiApplication>
#include <QImageReader>
#include <QJsonDocument>
#include <QMimeData>
#include <QThreadPool>

#include <algorithm>
#include <utility>

using namespace Qt::StringLiterals;

namespace kodosi {
using namespace chat;
namespace {
bool knownItem(const QJsonValue& value)
{
    static const QSet<QString> kinds { u"person"_s, u"text"_s, u"tool"_s,
        u"pictures"_s, u"turn"_s, u"note"_s, u"reasoning"_s,
        u"canvasFile"_s, u"sources"_s };
    const auto item = value.toObject();
    return item.value(u"id"_s).isString() && item.value(u"at"_s).isDouble()
        && kinds.contains(kindOf(item));
}

bool knownState(const QJsonValue& value)
{
    static const QSet<QString> states { u"away"_s, u"idle"_s, u"working"_s,
        u"asking"_s };
    return states.contains(value.toString());
}
}

SessionChat::SessionChat(CommandSink& runtime, CanvasDocuments& documents, QString sessionId, QObject* parent)
    : QObject(parent)
    , m_runtime(runtime)
    , m_documents(&documents)
    , m_sessionId(std::move(sessionId))
{
    m_aloneWait.setSingleShot(true);
    m_aloneWait.setInterval(8000);
    connect(&m_aloneWait, &QTimer::timeout, this, [this] { finishAlone(false); });
    connect(this, &SessionChat::stateChanged, this, &SessionChat::deliverAlone);
    connect(this, &SessionChat::asksChanged, this, &SessionChat::picksChanged);
    connect(&m_attachments, &DraftAttachments::refused, this, &SessionChat::refuse);
}

SessionChat::~SessionChat()
{
    if (m_documents && !m_pipe.isEmpty())
        m_documents->close(m_pipe);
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
    if (!watched() || !m_pipe.isEmpty() || !m_documents)
        return;
    m_awaitsSnapshot = true;
    m_pipe = m_documents->openChat(m_sessionId);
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
    if (m_documents && !m_pipe.isEmpty())
        m_documents->close(m_pipe);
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
    m_written.clear();
    m_thread.retain({});
    m_summaries.clear();
    m_ask.clear();
    m_tasks.clear();
    m_queued.clear();
    m_album.clear();
    m_helpers.clear();
    m_facts.clear();
    m_commands.clear();
    m_settings.clear();
    m_peers.clear();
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
            { u"revision"_s, static_cast<qint64>(m_chat->revision) } });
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
    if (!m_documents || m_pipe.isEmpty())
        return false;
    if (m_documents->send(m_pipe, QString::fromLatin1(QJsonDocument(request).toJson(QJsonDocument::Compact).toBase64())))
        return true;
    m_awaitsSnapshot = true;
    setLinked(false);
    return false;
}

void SessionChat::pipeOpened()
{
    m_awaitsSnapshot = true;
    setLinked(false);
}

void SessionChat::lose(const QString& reason)
{
    m_failure = reason;
    setLinked(false);
    emit stateChanged();
    finishAlone(false);
}

void SessionChat::pipeClosed()
{
    m_pipe.clear();
    setLinked(false);
    finishAlone(false);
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
    if (!m_documents || m_pipe.isEmpty())
        return;
    m_awaitsSnapshot = true;
    setLinked(false);
    m_documents->renew(m_pipe);
}

std::optional<SessionChat::Snapshot> SessionChat::snapshotFrom(const QJsonObject& value)
{
    const auto items = value.value(u"items"_s);
    if (!value.value(u"revision"_s).isDouble() || !knownState(value.value(u"state"_s))
        || !value.value(u"facts"_s).isObject() || !items.isArray())
        return std::nullopt;
    Snapshot chat;
    chat.destination = text(value, "destination");
    if (chat.destination.isEmpty())
        return std::nullopt;
    chat.revision = static_cast<quint64>(value.value(u"revision"_s).toDouble());
    chat.state = value.value(u"state"_s).toString();
    chat.now = value.value(u"now"_s).toObject();
    chat.facts = value.value(u"facts"_s).toObject();
    chat.rows = value.value(u"rows"_s).toArray();
    for (const auto& item : items.toArray()) {
        if (!knownItem(item))
            return std::nullopt;
        chat.items.append(item.toObject());
    }
    chat.asks = value.value(u"asks"_s).toArray();
    chat.queued = value.value(u"queued"_s).toArray();
    chat.tasks = value.value(u"tasks"_s).toArray();
    chat.helpers = value.value(u"helpers"_s).toArray();
    chat.commands = value.value(u"commands"_s).toArray();
    chat.settings = value.value(u"settings"_s).toArray();
    chat.peers = value.value(u"peers"_s).toArray();
    return chat;
}

QJsonObject* SessionChat::Snapshot::lastItem(const QString& id)
{
    const auto item = std::find_if(items.rbegin(), items.rend(),
        [&id](const QJsonObject& known) { return text(known, "id") == id; });
    return item == items.rend() ? nullptr : &*item;
}

bool SessionChat::apply(Snapshot& chat, const QJsonObject& change)
{
    const auto kind = change.value(u"change"_s).toString();
    if (kind == "insert"_L1) {
        const auto index = change.value(u"index"_s).toInt(-1);
        const auto items = change.value(u"items"_s);
        if (index < 0 || index > chat.items.size() || !items.isArray())
            return false;
        const auto rows = items.toArray();
        if (!std::ranges::all_of(rows, knownItem))
            return false;
        auto out = chat.items.insert(index, rows.size(), QJsonObject {});
        for (const auto& row : rows)
            *out++ = row.toObject();
    } else if (kind == "item"_L1) {
        const auto item = change.value(u"item"_s);
        if (!knownItem(item))
            return false;
        if (auto* found = chat.lastItem(text(item.toObject(), "id")))
            *found = item.toObject();
        else
            chat.items.append(item.toObject());
    } else if (kind == "text"_L1) {
        auto* item = chat.lastItem(text(change, "id"));
        if (!item || (kindOf(*item) != "text"_L1 && kindOf(*item) != "reasoning"_L1))
            return false;
        auto values = body(*item);
        values.insert(u"text"_s, text(values, "text") + text(change, "text"));
        item->insert(u"body"_s, values);
    } else if (kind == "toolText"_L1) {
        auto* item = chat.lastItem(text(change, "id"));
        if (!item || kindOf(*item) != "tool"_L1)
            return false;
        auto values = body(*item);
        auto tool = toolOf(*item);
        auto detail = tool.value(u"detail"_s).toObject();
        const auto shape = detailKind(tool);
        if (shape != "command"_L1 && shape != "plan"_L1)
            return false;
        const auto key = shape == "command"_L1 ? u"output"_s : u"text"_s;
        auto words = detail.value(key).toString() + text(change, "text");
        if (const auto clip = change.value(u"clip"_s).toObject(); !clip.isEmpty()) {
            const auto head = clip.value(u"head"_s).toInt(-1);
            const auto tail = clip.value(u"tail"_s).toInt(-1);
            if (head < 0 || tail < 0 || head > words.size() - tail)
                return false;
            words = words.left(head) + text(clip, "separator") + words.right(tail);
        }
        detail.insert(key, words);
        tool.insert(u"detail"_s, detail);
        values.insert(u"tool"_s, tool);
        item->insert(u"body"_s, values);
    } else if (kind == "remove"_L1) {
        const auto id = text(change, "id");
        chat.items.removeIf([&id](const QJsonObject& item) { return text(item, "id") == id; });
    } else if (kind == "asks"_L1) {
        chat.asks = change.value(u"asks"_s).toArray();
    } else if (kind == "queued"_L1) {
        chat.queued = change.value(u"queued"_s).toArray();
    } else if (kind == "tasks"_L1) {
        chat.tasks = change.value(u"tasks"_s).toArray();
    } else if (kind == "helpers"_L1) {
        chat.helpers = change.value(u"helpers"_s).toArray();
    } else if (kind == "commands"_L1) {
        chat.commands = change.value(u"commands"_s).toArray();
    } else if (kind == "settings"_L1) {
        chat.settings = change.value(u"settings"_s).toArray();
    } else if (kind == "peers"_L1) {
        chat.peers = change.value(u"peers"_s).toArray();
    } else if (kind == "facts"_L1) {
        chat.facts = change.value(u"facts"_s).toObject();
    } else if (kind == "state"_L1) {
        if (!knownState(change.value(u"state"_s)))
            return false;
        chat.state = change.value(u"state"_s).toString();
        chat.now = change.value(u"now"_s).toObject();
    } else if (kind == "reset"_L1) {
        chat.destination = text(change, "destination");
        if (chat.destination.isEmpty())
            return false;
        chat.items.clear();
        chat.rows = {};
        chat.asks = {};
        chat.tasks = {};
        chat.helpers = {};
    } else {
        return false;
    }
    return true;
}

void SessionChat::receive(const QByteArray& frame)
{
    const auto value = QJsonDocument::fromJson(frame).object();
    const auto unreadable = [this] {
        qWarning().noquote() << "A chat frame could not be read";
        if (!m_awaitsSnapshot)
            renew();
    };
    if (value.contains(u"answerRejected"_s)) {
        const auto id = text(value, "answerRejected");
        const auto reply = std::ranges::find_if(m_replies, [&id](const Reply& entry) { return text(entry.question, "id") == id; });
        if (m_awaitsSnapshot || reply == m_replies.end() || reply->state != Reply::State::Sent)
            return;
        reply->state = Reply::State::Unconfirmed;
        refreshQuestion();
        return;
    }
    if (value.contains(u"draft"_s)) {
        m_storedDraft = value.value(u"draft"_s).toObject();
        return;
    }
    if (value.contains(u"snapshot"_s)) {
        auto chat = snapshotFrom(value.value(u"snapshot"_s).toObject());
        if (!chat) {
            unreadable();
            return;
        }
        m_awaitsSnapshot = false;
        m_chat = std::move(chat);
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
    const auto changes = update.value(u"changes"_s);
    if (!update.value(u"revision"_s).isDouble() || !changes.isArray()) {
        unreadable();
        return;
    }
    const auto revision = static_cast<quint64>(update.value(u"revision"_s).toDouble());
    if (m_awaitsSnapshot || !m_chat || revision <= m_chat->revision)
        return;
    if (revision != m_chat->revision + 1) {
        renew();
        return;
    }
    const auto listed = changes.toArray();
    const auto outline = update.value(u"outline"_s).toObject();
    if (outline.isEmpty() && grows(listed)) {
        for (const auto& value : listed) {
            const auto change = value.toObject();
            if (!apply(*m_chat, change)) {
                unreadable();
                return;
            }
            if (!m_needsShape)
                m_written[text(change, "id")].pending = true;
        }
        m_chat->revision = revision;
        if (m_visible)
            flushText();
        return;
    }
    auto chat = *m_chat;
    for (const auto& change : listed) {
        if (!apply(chat, change.toObject())) {
            unreadable();
            return;
        }
    }
    if (!outline.isEmpty()) {
        const auto from = outline.value(u"from"_s).toInt(-1);
        if (from < 0 || from > chat.rows.size() || !outline.value(u"rows"_s).isArray()) {
            unreadable();
            return;
        }
        while (chat.rows.size() > from)
            chat.rows.removeLast();
        for (const auto& row : outline.value(u"rows"_s).toArray())
            chat.rows.append(row);
    }
    chat.revision = revision;
    const bool stateMoved = chat.state != m_chat->state;
    const bool questionsChanged = chat.asks != m_chat->asks || chat.destination != m_chat->destination;
    const bool folderChanged = chat.facts.value(u"folder"_s) != m_chat->facts.value(u"folder"_s);
    m_chat = std::move(chat);
    followDraft();
    if (questionsChanged)
        reconcileReplies(false);
    else if (folderChanged && asking())
        refreshQuestion();
    shape();
    if (stateMoved)
        emit stateChanged();
}

bool SessionChat::grows(const QJsonArray& changes) const
{
    for (const auto& value : changes) {
        const auto change = value.toObject();
        const auto kind = text(change, "change");
        if (kind != "text"_L1 && kind != "toolText"_L1)
            return false;
        if (!m_needsShape && !m_written.contains(text(change, "id")))
            return false;
    }
    return true;
}

SessionChats::SessionChats(CommandSink& commands, CanvasDocuments& documents, SessionCatalogModel& sessions, QObject* parent)
    : QObject(parent)
    , m_commands(commands)
    , m_documents(documents)
    , m_sessions(sessions)
{
    connect(&documents, &CanvasDocuments::opened, this, [this](const QString& pipe) {
        if (auto* chat = byPipe(pipe))
            chat->pipeOpened();
    });
    connect(&documents, &CanvasDocuments::chatReceived, this, [this](const QString& pipe, const QByteArray& frame) {
        if (auto* chat = byPipe(pipe))
            chat->receive(frame);
    });
    connect(&documents, &CanvasDocuments::lost, this, [this](const QString& pipe, const QString& reason) {
        if (auto* chat = byPipe(pipe))
            chat->lose(reason);
    });
    connect(&documents, &CanvasDocuments::closed, this, [this](const QString& pipe) {
        if (auto* chat = byPipe(pipe))
            chat->pipeClosed();
    });
    connect(&sessions, &SessionCatalogModel::authoritativeSnapshotApplied, this, &SessionChats::forgetClosed);
    // A copy in another view or application supersedes an unfinished download.
    if (qobject_cast<QGuiApplication*>(QCoreApplication::instance()))
        connect(QGuiApplication::clipboard(), &QClipboard::dataChanged, this, [this] { ++m_copyRequest; });
}

SessionChat* SessionChats::chat(const QString& sessionId)
{
    auto* chat = m_chats.value(sessionId);
    if (chat == nullptr) {
        chat = new SessionChat(m_commands, m_documents, sessionId, this);
        m_chats.insert(sessionId, chat);
    }
    return chat;
}

QString SessionChats::modelName(const QString& model, const QVariantMap& models)
{
    return ChatWords::modelName(model, models);
}

void SessionChats::reopenWatched()
{
    for (auto* chat : std::as_const(m_chats))
        chat->openIfNeeded();
}

void SessionChats::reset()
{
    ++m_copyRequest;
    // The catalog has changed account. A tile can still be waiting for QML to detach.
    for (auto* chat : std::exchange(m_chats, {}))
        chat->retire();
}

void SessionChat::retire()
{
    m_documents.clear();
    pipeClosed();
    deleteLater();
}

void SessionChats::pictureFile(const QString& sessionId, const QString& name, bool smallCopy, std::function<void(const QString&)> done)
{
    const auto* chat = m_chats.value(sessionId);
    const auto pipe = chat ? m_documents.connection(chat->pipe()) : QString {};
    if (pipe.isEmpty()) {
        done({});
        return;
    }
    m_commands.ask("chat.picture"_L1, { { u"pipe"_s, pipe }, { u"name"_s, name }, { u"small"_s, smallCopy } }, this,
        [done = std::move(done)](const CommandSink::Answer& answer) {
            if (!answer)
                qInfo().noquote() << "A picture of a chat did not come:" << answer.error().message;
            done(answer ? answer->value("file"_L1).toString() : QString {});
        });
}

quint32 SessionChats::copyPicture(const QString& sessionId, const QString& name)
{
    const auto request = ++m_copyRequest;
    pictureFile(sessionId, name, false, [this, request, chat = QPointer(m_chats.value(sessionId))](const QString& file) {
        if (file.isEmpty() || request != m_copyRequest || !chat)
            return;
        QThreadPool::globalInstance()->start([owner = QPointer(this), request, chat, file] {
            QImageReader reader(file);
            reader.setAutoTransform(true);
            auto picture = reader.read();
            if (picture.isNull())
                return;
            QMetaObject::invokeMethod(QCoreApplication::instance(), [owner, request, chat, picture = std::move(picture)] {
                if (!owner || request != owner->m_copyRequest || !chat || owner->m_chats.value(chat->sessionId()) != chat)
                    return;
                auto* clipboard = QGuiApplication::clipboard();
                clipboard->setImage(picture);
                const auto* data = clipboard->mimeData();
                if (owner && data && data->hasImage())
                    emit owner->pictureCopied(request);
            });
        });
    });
    return request;
}

void SessionChats::cancelPictureCopy(quint32 request)
{
    if (request == m_copyRequest)
        ++m_copyRequest;
}

void SessionChats::savePicture(const QString& sessionId, const QString& name)
{
    pictureFile(sessionId, name, false, [owner = QPointer(this), name](const QString& file) {
        if (file.isEmpty())
            return;
        QThreadPool::globalInstance()->start([owner, name, file] {
            QFile picture(file);
            if (!picture.open(QIODevice::ReadOnly))
                return;
            QMetaObject::invokeMethod(QCoreApplication::instance(), [owner, name, content = picture.readAll()] {
                if (owner)
                    emit owner->copyReady(name, content);
            });
        });
    });
}

void SessionChats::sendAlone(const QString& request, const QString& sessionId, const QString& incarnation, const QString& agent,
    const QString& words)
{
    chat(sessionId)->sendAlone(words, agent, incarnation, [this, request](const bool sent) { emit aloneSent(request, sent); });
}

SessionChat* SessionChats::byPipe(const QString& pipe) const
{
    if (pipe.isEmpty())
        return nullptr;
    for (auto* chat : m_chats) {
        if (chat->pipe() == pipe)
            return chat;
    }
    return nullptr;
}

void SessionChats::forgetClosed()
{
    for (auto entry = m_chats.begin(); entry != m_chats.end();) {
        if (!m_sessions.session(entry.key()) && !entry.value()->watched() && !entry.value()->sending()) {
            entry.value()->deleteLater();
            entry = m_chats.erase(entry);
        } else {
            ++entry;
        }
    }
}

}
