#include "presentation/chat/SessionChats.hpp"
#include "presentation/CanvasDocuments.hpp"
#include "presentation/SessionCatalogModel.hpp"
#include "presentation/chat/ChatWords.hpp"

#include <QClipboard>
#include <QCoreApplication>
#include <QDebug>
#include <QFile>
#include <QGuiApplication>
#include <QImageReader>
#include <QMimeData>
#include <QPointer>
#include <QThreadPool>

#include <utility>

using namespace Qt::StringLiterals;

namespace kodosi {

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

void SessionChats::prompt(const QString& request, const QString& sessionId, const QString& incarnation, const QString& agent,
    const QString& words)
{
    m_commands.ask("chat.prompt"_L1, { { u"sessionId"_s, sessionId }, { u"incarnationId"_s, incarnation }, { u"agent"_s, agent }, { u"text"_s, words } },
        this, [this, request](const CommandSink::Answer& answer) {
            if (!answer)
                m_commands.report(answer.error());
            emit prompted(request, answer.has_value());
        });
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
