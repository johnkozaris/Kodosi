#pragma once

#include "presentation/chat/SessionChat.hpp"

#include <QByteArray>
#include <QHash>
#include <QObject>
#include <QString>
#include <QVariantMap>

#include <functional>

namespace kodosi {
class CanvasDocuments;
class SessionCatalogModel;

/// The conversation of each session, and what the views want from them.
class SessionChats final : public QObject {
    Q_OBJECT

public:
    SessionChats(CommandSink& commands, CanvasDocuments& documents, SessionCatalogModel& sessions, QObject* parent = nullptr);

    Q_INVOKABLE kodosi::SessionChat* chat(const QString& sessionId);
    Q_INVOKABLE [[nodiscard]] static QString modelName(const QString& model, const QVariantMap& models);
    void reopenWatched();
    void reset();
    void forgetClosed();
    void pictureFile(const QString& sessionId, const QString& name, bool smallCopy, std::function<void(const QString&)> done);
    Q_INVOKABLE quint32 copyPicture(const QString& sessionId, const QString& name);
    Q_INVOKABLE void cancelPictureCopy(quint32 request);
    Q_INVOKABLE void savePicture(const QString& sessionId, const QString& name);
    /// Gives these words to this agent, in this run of the session and nowhere else. The request names the answer.
    Q_INVOKABLE void prompt(const QString& request, const QString& sessionId, const QString& incarnation, const QString& agent,
        const QString& words);

signals:
    void pictureCopied(quint32 request);
    void copyReady(const QString& name, const QByteArray& content);
    void prompted(const QString& request, bool arrived);

private:
    [[nodiscard]] SessionChat* byPipe(const QString& pipe) const;

    CommandSink& m_commands;
    CanvasDocuments& m_documents;
    SessionCatalogModel& m_sessions;
    QHash<QString, SessionChat*> m_chats;
    quint32 m_copyRequest = 0;
};

}
