#include "presentation/chat/SessionChat.hpp"
#include "presentation/chat/ChatItem.hpp"
#include "presentation/AgentPictures.hpp"
#include "presentation/CanvasDocuments.hpp"
#include "presentation/chat/ChatWords.hpp"
#include "presentation/Link.hpp"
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
#include <QUuid>

#include <algorithm>
#include <utility>

namespace kodosi {
using namespace chat;
namespace {
bool knownItem(const QJsonValue& value)
{
    static const QSet<QString> kinds { QStringLiteral("person"), QStringLiteral("text"), QStringLiteral("tool"),
        QStringLiteral("pictures"), QStringLiteral("turn"), QStringLiteral("note"), QStringLiteral("reasoning"),
        QStringLiteral("canvasFile"), QStringLiteral("sources") };
    const auto item = value.toObject();
    return item.value(QStringLiteral("id")).isString() && item.value(QStringLiteral("at")).isDouble()
        && kinds.contains(kindOf(item));
}

bool knownState(const QJsonValue& value)
{
    static const QSet<QString> states { QStringLiteral("away"), QStringLiteral("idle"), QStringLiteral("working"),
        QStringLiteral("asking") };
    return states.contains(value.toString());
}
}

SessionChat::SessionChat(CanvasDocuments& documents, QString sessionId, QObject* parent)
    : QObject(parent)
    , m_documents(&documents)
    , m_sessionId(std::move(sessionId))
{
    m_aloneWait.setSingleShot(true);
    m_aloneWait.setInterval(8000);
    connect(&m_aloneWait, &QTimer::timeout, this, [this] { finishAlone(false); });
    connect(this, &SessionChat::stateChanged, this, &SessionChat::deliverAlone);
    connect(this, &SessionChat::asksChanged, this, &SessionChat::picksChanged);
}

SessionChat::~SessionChat()
{
    if (m_documents && !m_pipe.isEmpty())
        m_documents->close(m_pipe);
    clearAttachments();
    removePictureFiles(m_sent.pictures);
}

QString SessionChat::state() const
{
    return m_chat ? m_chat->state : QStringLiteral("away");
}

bool SessionChat::working() const
{
    const auto now = state();
    return now == QStringLiteral("working") || now == QStringLiteral("asking");
}

bool SessionChat::canWrite() const
{
    return m_linked && state() != QStringLiteral("away");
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
    request({ { QStringLiteral("do"), QStringLiteral("unqueue") }, { QStringLiteral("id"), id } });
}

bool SessionChat::handOff(const QString& sessionId)
{
    if (!canWrite() || !std::ranges::any_of(m_chat->peers, [&sessionId](const QJsonValue& peer) {
            return text(peer.toObject(), "terminal") == sessionId;
        }))
        return false;
    return request({ { QStringLiteral("do"), QStringLiteral("handOff") },
        { QStringLiteral("destination"), m_chat->destination }, { QStringLiteral("terminal"), sessionId } });
}

void SessionChat::stop()
{
    if (canWrite() && working())
        request({ { QStringLiteral("do"), QStringLiteral("stop") }, { QStringLiteral("destination"), m_chat->destination },
            { QStringLiteral("revision"), static_cast<qint64>(m_chat->revision) } });
}

void SessionChat::askSettings()
{
    if (canWrite())
        request({ { QStringLiteral("do"), QStringLiteral("settings") }, { QStringLiteral("destination"), m_chat->destination } });
}

void SessionChat::set(const QString& key, const QString& value)
{
    if (!canWrite())
        return;
    for (qsizetype index = 0; index < m_chat->settings.size(); ++index) {
        auto setting = m_chat->settings.at(index).toObject();
        if (text(setting, "key") != key || setting.value(QStringLiteral("locked")).toBool())
            continue;
        if (!request({ { QStringLiteral("do"), QStringLiteral("set") }, { QStringLiteral("destination"), m_chat->destination },
                { QStringLiteral("key"), key }, { QStringLiteral("value"), value } }))
            return;
        setting.insert(QStringLiteral("value"), value);
        setting.remove(QStringLiteral("refusal"));
        m_chat->settings.replace(index, setting);
        shape();
        return;
    }
}

void SessionChat::toggle(const QString& id)
{
    if (!m_opened.removeOne(id))
        m_opened.append(id);
    emit openedChanged();
}

void SessionChat::ensureOpen(const QString& id)
{
    if (id.isEmpty() || m_opened.contains(id))
        return;
    m_opened.append(id);
    emit openedChanged();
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
    const auto items = value.value(QStringLiteral("items"));
    if (!value.value(QStringLiteral("revision")).isDouble() || !knownState(value.value(QStringLiteral("state")))
        || !value.value(QStringLiteral("facts")).isObject() || !items.isArray())
        return std::nullopt;
    Snapshot chat;
    chat.destination = text(value, "destination");
    if (chat.destination.isEmpty())
        return std::nullopt;
    chat.revision = static_cast<quint64>(value.value(QStringLiteral("revision")).toDouble());
    chat.state = value.value(QStringLiteral("state")).toString();
    chat.now = value.value(QStringLiteral("now")).toObject();
    chat.facts = value.value(QStringLiteral("facts")).toObject();
    chat.rows = value.value(QStringLiteral("rows")).toArray();
    for (const auto& item : items.toArray()) {
        if (!knownItem(item))
            return std::nullopt;
        chat.items.append(item.toObject());
    }
    chat.asks = value.value(QStringLiteral("asks")).toArray();
    chat.queued = value.value(QStringLiteral("queued")).toArray();
    chat.tasks = value.value(QStringLiteral("tasks")).toArray();
    chat.helpers = value.value(QStringLiteral("helpers")).toArray();
    chat.commands = value.value(QStringLiteral("commands")).toArray();
    chat.settings = value.value(QStringLiteral("settings")).toArray();
    chat.peers = value.value(QStringLiteral("peers")).toArray();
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
    const auto kind = change.value(QStringLiteral("change")).toString();
    if (kind == QStringLiteral("insert")) {
        const auto index = change.value(QStringLiteral("index")).toInt(-1);
        const auto items = change.value(QStringLiteral("items"));
        if (index < 0 || index > chat.items.size() || !items.isArray())
            return false;
        const auto rows = items.toArray();
        if (!std::ranges::all_of(rows, knownItem))
            return false;
        auto out = chat.items.insert(index, rows.size(), QJsonObject {});
        for (const auto& row : rows)
            *out++ = row.toObject();
    } else if (kind == QStringLiteral("item")) {
        const auto item = change.value(QStringLiteral("item"));
        if (!knownItem(item))
            return false;
        if (auto* found = chat.lastItem(text(item.toObject(), "id")))
            *found = item.toObject();
        else
            chat.items.append(item.toObject());
    } else if (kind == QStringLiteral("text")) {
        auto* item = chat.lastItem(text(change, "id"));
        if (!item || (kindOf(*item) != QStringLiteral("text") && kindOf(*item) != QStringLiteral("reasoning")))
            return false;
        auto values = body(*item);
        values.insert(QStringLiteral("text"), text(values, "text") + text(change, "text"));
        item->insert(QStringLiteral("body"), values);
    } else if (kind == QStringLiteral("toolText")) {
        auto* item = chat.lastItem(text(change, "id"));
        if (!item || kindOf(*item) != QStringLiteral("tool"))
            return false;
        auto values = body(*item);
        auto tool = toolOf(*item);
        auto detail = tool.value(QStringLiteral("detail")).toObject();
        const auto shape = detailKind(tool);
        if (shape != QStringLiteral("command") && shape != QStringLiteral("plan"))
            return false;
        const auto key = shape == QStringLiteral("command") ? QStringLiteral("output") : QStringLiteral("text");
        auto words = detail.value(key).toString() + text(change, "text");
        if (const auto clip = change.value(QStringLiteral("clip")).toObject(); !clip.isEmpty()) {
            const auto head = clip.value(QStringLiteral("head")).toInt(-1);
            const auto tail = clip.value(QStringLiteral("tail")).toInt(-1);
            if (head < 0 || tail < 0 || head > words.size() - tail)
                return false;
            words = words.left(head) + text(clip, "separator") + words.right(tail);
        }
        detail.insert(key, words);
        tool.insert(QStringLiteral("detail"), detail);
        values.insert(QStringLiteral("tool"), tool);
        item->insert(QStringLiteral("body"), values);
    } else if (kind == QStringLiteral("remove")) {
        const auto id = text(change, "id");
        chat.items.removeIf([&id](const QJsonObject& item) { return text(item, "id") == id; });
    } else if (kind == QStringLiteral("asks")) {
        chat.asks = change.value(QStringLiteral("asks")).toArray();
    } else if (kind == QStringLiteral("queued")) {
        chat.queued = change.value(QStringLiteral("queued")).toArray();
    } else if (kind == QStringLiteral("tasks")) {
        chat.tasks = change.value(QStringLiteral("tasks")).toArray();
    } else if (kind == QStringLiteral("helpers")) {
        chat.helpers = change.value(QStringLiteral("helpers")).toArray();
    } else if (kind == QStringLiteral("commands")) {
        chat.commands = change.value(QStringLiteral("commands")).toArray();
    } else if (kind == QStringLiteral("settings")) {
        chat.settings = change.value(QStringLiteral("settings")).toArray();
    } else if (kind == QStringLiteral("peers")) {
        chat.peers = change.value(QStringLiteral("peers")).toArray();
    } else if (kind == QStringLiteral("facts")) {
        chat.facts = change.value(QStringLiteral("facts")).toObject();
    } else if (kind == QStringLiteral("state")) {
        if (!knownState(change.value(QStringLiteral("state"))))
            return false;
        chat.state = change.value(QStringLiteral("state")).toString();
        chat.now = change.value(QStringLiteral("now")).toObject();
    } else if (kind == QStringLiteral("reset")) {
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
    if (value.contains(QStringLiteral("answerRejected"))) {
        const auto id = text(value, "answerRejected");
        const auto reply = std::ranges::find_if(m_replies, [&id](const Reply& entry) { return text(entry.question, "id") == id; });
        if (m_awaitsSnapshot || reply == m_replies.end() || reply->state != Reply::State::Sent)
            return;
        reply->state = Reply::State::Unconfirmed;
        refreshQuestion();
        return;
    }
    if (value.contains(QStringLiteral("draft"))) {
        m_storedDraft = value.value(QStringLiteral("draft")).toObject();
        return;
    }
    if (value.contains(QStringLiteral("snapshot"))) {
        auto chat = snapshotFrom(value.value(QStringLiteral("snapshot")).toObject());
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
    const auto update = value.value(QStringLiteral("update")).toObject();
    const auto changes = update.value(QStringLiteral("changes"));
    if (!update.value(QStringLiteral("revision")).isDouble() || !changes.isArray()) {
        unreadable();
        return;
    }
    const auto revision = static_cast<quint64>(update.value(QStringLiteral("revision")).toDouble());
    if (m_awaitsSnapshot || !m_chat || revision <= m_chat->revision)
        return;
    if (revision != m_chat->revision + 1) {
        renew();
        return;
    }
    const auto listed = changes.toArray();
    const auto outline = update.value(QStringLiteral("outline")).toObject();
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
        const auto from = outline.value(QStringLiteral("from")).toInt(-1);
        if (from < 0 || from > chat.rows.size() || !outline.value(QStringLiteral("rows")).isArray()) {
            unreadable();
            return;
        }
        while (chat.rows.size() > from)
            chat.rows.removeLast();
        for (const auto& row : outline.value(QStringLiteral("rows")).toArray())
            chat.rows.append(row);
    }
    chat.revision = revision;
    const bool stateMoved = chat.state != m_chat->state;
    const bool questionsChanged = chat.asks != m_chat->asks || chat.destination != m_chat->destination;
    const bool folderChanged = chat.facts.value(QStringLiteral("folder")) != m_chat->facts.value(QStringLiteral("folder"));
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
        if (kind != QStringLiteral("text") && kind != QStringLiteral("toolText"))
            return false;
        if (!m_needsShape && !m_written.contains(text(change, "id")))
            return false;
    }
    return true;
}

void SessionChat::follow(const QString& link, const QString& otherComputer)
{
    const auto decision = followLink(link, otherComputer);
    if (decision.action == LinkDecision::Action::Ask)
        emit linkQuestionRequested(decision.url, decision.shown);
    else if (decision.action == LinkDecision::Action::Refuse)
        emit linkRefused(decision.shown, decision.reason);
}

SessionChats::SessionChats(CanvasDocuments& documents, SessionCatalogModel& sessions, QObject* parent)
    : QObject(parent)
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
        chat = new SessionChat(m_documents, sessionId, this);
        m_chats.insert(sessionId, chat);
    }
    return chat;
}

QString SessionChats::modelName(const QString& model, const QVariantMap& models)
{
    return ChatWords::modelName(model, models);
}

QString SessionChats::modeIcon(const QString& mode)
{
    return ChatWords::modeIcon(mode);
}

void SessionChats::apply(const QJsonObject& event)
{
    if (const auto done = m_pictureRequests.take(event.value(QStringLiteral("requestId")).toString())) {
        const auto file = event.value(QStringLiteral("type")).toString() == QStringLiteral("chat.result")
            ? event.value(QStringLiteral("file")).toString() : QString {};
        if (file.isEmpty())
            qInfo().noquote() << "A picture of a chat did not come:" << event.value(QStringLiteral("message")).toString();
        done(file);
        return;
    }
    for (auto* chat : std::as_const(m_chats)) {
        if (chat->answered(event))
            return;
    }
}

void SessionChats::abandonPending(const QString& reason)
{
    ++m_copyRequest;
    for (auto* chat : std::as_const(m_chats))
        chat->abandonSend(reason);
    for (const auto& done : std::exchange(m_pictureRequests, {}))
        done({});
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
    for (const auto& done : std::exchange(m_pictureRequests, {}))
        done({});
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
    const auto request = QUuid::createUuidV7().toString(QUuid::WithoutBraces);
    const QJsonObject asked { { QStringLiteral("type"), QStringLiteral("chat.picture") }, { QStringLiteral("requestId"), request },
        { QStringLiteral("pipe"), pipe }, { QStringLiteral("name"), name }, { QStringLiteral("small"), smallCopy } };
    if (pipe.isEmpty() || !m_documents.commands().send(QJsonDocument(asked).toJson(QJsonDocument::Compact))) {
        done({});
        return;
    }
    m_pictureRequests.insert(request, std::move(done));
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
        if (!m_sessions.containsSession(entry.key()) && !entry.value()->watched() && !entry.value()->sending()) {
            entry.value()->deleteLater();
            entry = m_chats.erase(entry);
        } else {
            ++entry;
        }
    }
}

}
