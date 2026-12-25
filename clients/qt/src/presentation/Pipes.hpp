#pragma once

#include "runtime/RuntimeBridge.hpp"

#include <QByteArray>
#include <QHash>
#include <QJsonObject>
#include <QObject>
#include <QString>

#include <functional>
#include <memory>

namespace kodosi {
class SessionCatalogModel;

/// The pipes to things of sessions: files, the browser, the screen and chats. One opens again when it breaks.
class Pipes final : public QObject {
    Q_OBJECT

public:
    Pipes(
        CommandSink& commands, VideoWatcher& videos, SessionCatalogModel& sessions, QObject* parent = nullptr);
    ~Pipes() override;

    Q_INVOKABLE [[nodiscard]] QString open(const QString& sessionId, const QString& key);
    [[nodiscard]] QString openChat(const QString& sessionId);
    [[nodiscard]] QString openVideo(const QString& sessionId, const QString& key, std::shared_ptr<VideoSink> sink);
    /// Sends a whole frame. A motion can stay behind when the runtime is busy, because the next one says more.
    bool sendFrame(const QString& pipe, const QByteArray& frame, bool motion = false);
    /// The same for a page, which gives and takes its frames in base64.
    Q_INVOKABLE void send(const QString& pipe, const QString& frame);
    [[nodiscard]] QString connection(const QString& pipe) const;
    Q_INVOKABLE void close(const QString& pipe);
    void renew(const QString& pipe);
    void renewPipes();
    void closeAll();

signals:
    void opened(const QString& pipe);
    void received(const QString& pipe, const QString& frame);
    void chatReceived(const QString& pipe, const QByteArray& frame);
    void lost(const QString& pipe, const QString& reason);
    void closed(const QString& pipe, const QString& reason);
    void resetAll();

private:
    struct Pipe {
        QString sessionId;
        QString key;
        std::shared_ptr<VideoSink> video;
        bool watched = false;
        QString connection;
        /// Frames go both ways.
        bool isOpen = false;
    };

    QString openPipe(const QString& sessionId, const QString& key, std::shared_ptr<VideoSink> video);
    /// Opens a connection for the pipe. What an earlier one still says goes to nobody.
    void connectPipe(const QString& pipe, const QString& connection);
    void disconnectPipe(Pipe& open);
    void hear(QLatin1StringView type, std::function<void(const QString& pipe, Pipe& open, const QJsonObject& event)> heard);
    [[nodiscard]] QHash<QString, Pipe>::iterator byConnection(const QString& connection);
    void unwatch(Pipe& open);
    void remove(const QString& pipe);
    void observe();

    CommandSink& m_commands;
    VideoWatcher& m_videos;
    SessionCatalogModel& m_sessions;
    QHash<QString, Pipe> m_open;
};
}
