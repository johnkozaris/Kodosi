#pragma once

#include <QByteArray>
#include <QHash>
#include <QJsonObject>
#include <QList>
#include <QMutex>
#include <QObject>
#include <QString>
#include <QUrl>

#include <memory>
#include <optional>
#include <utility>

namespace kodosi {
class CommandSink;
class SessionCatalogModel;

/// The content of the files on a canvas. It comes from the session's computer in parts, and stays while the file does.
class CanvasFiles final : public QObject {
    Q_OBJECT

public:
    CanvasFiles(CommandSink& commands, SessionCatalogModel& sessions, QObject* parent = nullptr);

    /// Whether the newest content is here. If not, `loaded` or `failed` follows.
    Q_INVOKABLE bool load(const QString& sessionId, const QString& key);
    Q_INVOKABLE void saveCopy(const QString& sessionId, const QString& key);
    /// Asks for a picture that someone can draw on: the file itself, or what the browser shows now. `pictured` follows.
    Q_INVOKABLE void takePicture(const QString& sessionId, const QString& key);
    /// Says that what should be a picture cannot be read.
    Q_INVOKABLE void reportUnreadable();
    /// The address at which a web view or an image finds the content.
    Q_INVOKABLE [[nodiscard]] QString pageAddress(const QString& sessionId, const QString& key);
    Q_INVOKABLE [[nodiscard]] QString pictureAddress(const QString& sessionId, const QString& key);
    /// The type and the content of an address.
    [[nodiscard]] std::optional<std::pair<QByteArray, QByteArray>> published(const QUrl& address) const;
    /// The content of a picture's address, on any thread.
    [[nodiscard]] std::optional<QByteArray> published(int number) const;
    void reset();

signals:
    void loaded(const QString& sessionId, const QString& key);
    void failed(const QString& sessionId, const QString& key, const QString& message);
    void copyReady(const QString& name, const QByteArray& content);
    /// Without an address it did not come, and a note has said why.
    void pictured(const QString& sessionId, const QString& key, const QString& address);

private:
    struct File {
        QString sessionId;
        QString key;
        bool preview;

        bool operator==(const File&) const = default;
        friend size_t qHash(const File& file, size_t seed = 0) noexcept
        {
            return qHashMulti(seed, file.sessionId, file.key, file.preview);
        }
    };
    struct Reading {
        qint64 revision = 0;
        QByteArray data;
        int rounds = 0;
        /// What it is for.
        bool display = false;
        bool copy = false;
        bool drawing = false;
    };
    struct Stored {
        File file;
        qint64 revision = 0;
        QByteArray data;
    };
    struct Published {
        int number = 0;
        File file;
        qint64 revision = 0;
        QByteArray type;
        QByteArray data;
    };

    CommandSink& m_commands;
    SessionCatalogModel& m_sessions;
    /// The oldest first.
    QList<Stored> m_stored;
    QList<Published> m_published;
    /// Qt reads a large picture on a thread of its own.
    mutable QMutex m_publishing;
    int m_publishedCount = 0;
    QHash<File, std::shared_ptr<Reading>> m_readings;

    [[nodiscard]] QJsonObject item(const QString& sessionId, const QString& key) const;
    [[nodiscard]] bool keeps(const File& file, qint64 revision) const;
    void observe();
    /// Whether the newest content is here, as the last one of the store. If not, it is on its way.
    bool read(const QString& sessionId, const QString& key, bool Reading::* use);
    void begin(const File& file, qint64 revision, bool Reading::* use);
    void askPart(const File& file, const std::shared_ptr<Reading>& reading);
    void receivePart(const File& file, const std::shared_ptr<Reading>& reading, const QJsonObject& answer);
    void endReading(const File& file, const Reading& reading, const QString& failure);
    [[nodiscard]] int publish(const QString& sessionId, const QString& key);
};
}
