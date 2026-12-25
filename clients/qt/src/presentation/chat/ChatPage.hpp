#pragma once

#include <QDate>
#include <QHash>
#include <QJsonArray>
#include <QJsonObject>
#include <QList>
#include <QSet>
#include <QString>
#include <QStringList>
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

/// Lines of the thread, and what they need of it.
struct ChatLines {
    /// Where the words of an item stand that is still written.
    struct Written {
        qsizetype line = 0;
        qsizetype entry = -1;
        bool prose = false;
        bool pending = false;
    };

    QVariantList lines;
    ChatAlbum album;
    QHash<QString, Written> written;
    /// The texts that are still there, and the parts that a person can open.
    QSet<QString> kept;
    QSet<QString> expandable;
    /// Who spoke last and on which day. The next line says only what is new.
    QDate day;
    bool agentBefore = false;

    void add(const ChatLines& more);
};

/// A row of the conversation with its lines. They stay as long as all that they were made from.
struct ChatRowLines {
    struct Source {
        QJsonObject row;
        QList<QJsonObject> items;
        QJsonArray peers;
        QString folder;
        QStringList files;
        QDate day;
        bool agentBefore = false;

        bool operator==(const Source&) const = default;
    };

    Source source;
    ChatLines made;
};

/// The lines of a conversation as the thread shows them, made from all that its host knows.
class ChatPage : public ChatLines {
public:
    /// `rows` are those of the page before, and then of this one. Only what changed is made anew.
    ChatPage(const ChatSnapshot& chat, ChatTranscript& thread, QList<ChatRowLines>& rows);

    QVariantList queued;
    QVariantList helpers;

private:
    /// One row alone, after what stands above it.
    ChatPage(const ChatSnapshot& chat, ChatTranscript& thread, const ChatRowLines::Source& source);

    [[nodiscard]] QVariantMap begin(const QString& id, const QString& kind, qint64 at, bool agents);
    void addRow(const QJsonObject& row, const QList<QJsonObject>& items);
    void addMessage(const QString& id, qint64 at, const QJsonObject& message);
    void addQueued(const QJsonObject& message);
    void addHelper(const QJsonObject& helper);
    void addTrail(QVariantMap& line, const QJsonObject& trail, const QList<QJsonObject>& items);
    /// What a message brings, sent or still waiting.
    [[nodiscard]] QVariantMap contents(const QJsonObject& message, const QString& place);
    [[nodiscard]] QString peerSession(const QString& name, const QJsonValue& id = {}) const;

    const ChatSnapshot& m_chat;
    ChatTranscript& m_thread;
};

}
