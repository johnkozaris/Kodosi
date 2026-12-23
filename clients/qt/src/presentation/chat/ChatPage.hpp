#pragma once

#include <QDate>
#include <QHash>
#include <QJsonArray>
#include <QJsonObject>
#include <QSet>
#include <QString>
#include <QVariantList>
#include <QVariantMap>

namespace kodosi {
class ChatTranscript;
struct ChatSnapshot;

/// Pictures in the order they came, each once.
struct ChatAlbum {
    QVariantList pictures;
    QSet<QString> names;

    void add(const QVariantList& more);
};

[[nodiscard]] QVariantList chatPictures(const QJsonValue& pictures, const QString& place, const QString& words = {});
/// The first lines of a changed file.
[[nodiscard]] QVariantList chatLines(const QJsonArray& lines, qsizetype most);
/// What an agent does or did with a tool.
[[nodiscard]] QVariantMap chatStep(const QJsonObject& item, ChatTranscript& thread);

/// The lines of a conversation as the thread shows them, made from all that its host knows.
class ChatPage {
public:
    /// Where the words of an item stand that is still written.
    struct Written {
        qsizetype line = 0;
        qsizetype entry = -1;
        bool prose = false;
        bool pending = false;
    };

    ChatPage(const ChatSnapshot& chat, ChatTranscript& thread);

    QVariantList lines;
    QVariantList queued;
    QVariantList helpers;
    ChatAlbum album;
    QHash<QString, Written> written;
    /// The texts that are still there, and the parts that a person can open.
    QSet<QString> kept;
    QSet<QString> expandable;

private:
    [[nodiscard]] QVariantMap begin(const QString& id, const QString& kind, qint64 at, bool agents);
    void addRow(const QJsonObject& row);
    void addMessage(const QString& id, qint64 at, const QJsonObject& message);
    void addQueued(const QJsonObject& message);
    void addHelper(const QJsonObject& helper);
    void addTrail(QVariantMap& line, const QJsonObject& trail, const QList<QJsonObject>& items);
    /// What a message brings, sent or still waiting.
    [[nodiscard]] QVariantMap contents(const QJsonObject& message, const QString& place);
    [[nodiscard]] QString peerSession(const QString& name, const QJsonValue& id = {}) const;

    const ChatSnapshot& m_chat;
    ChatTranscript& m_thread;
    QDate m_day;
    bool m_agentBefore = false;
};

}
