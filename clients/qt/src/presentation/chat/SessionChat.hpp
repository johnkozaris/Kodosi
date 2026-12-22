#pragma once

#include "presentation/chat/ChatProse.hpp"
#include "presentation/DraftAttachments.hpp"
#include "presentation/KeyedListModel.hpp"

#include <QByteArray>
#include <QHash>
#include <QJsonArray>
#include <QJsonObject>
#include <QObject>
#include <QPointer>
#include <QSet>
#include <QStringList>
#include <QTimer>
#include <QUrl>
#include <QVariantList>
#include <QVariantMap>

#include <functional>
#include <memory>
#include <optional>

class QFileInfo;
class QIODevice;
class QMimeData;

namespace kodosi {
class CanvasDocuments;
class SessionCatalogModel;

class SessionChat final : public QObject {
    Q_OBJECT
    Q_PROPERTY(QString sessionId READ sessionId CONSTANT FINAL)
    Q_PROPERTY(bool loaded READ loaded NOTIFY threadChanged FINAL)
    Q_PROPERTY(kodosi::ChatTranscript* thread READ thread CONSTANT FINAL)
    Q_PROPERTY(bool empty READ empty NOTIFY threadChanged FINAL)
    Q_PROPERTY(QString state READ state NOTIFY stateChanged FINAL)
    Q_PROPERTY(bool working READ working NOTIFY stateChanged FINAL)
    Q_PROPERTY(bool canWrite READ canWrite NOTIFY stateChanged FINAL)
    Q_PROPERTY(QString failure READ failure NOTIFY stateChanged FINAL)
    Q_PROPERTY(QVariantMap ask READ ask NOTIFY asksChanged FINAL)
    Q_PROPERTY(bool asking READ asking NOTIFY asksChanged FINAL)
    Q_PROPERTY(bool waitingForAgent READ waitingForAgent NOTIFY asksChanged FINAL)
    Q_PROPERTY(bool unconfirmed READ unconfirmed NOTIFY asksChanged FINAL)
    Q_PROPERTY(QVariantMap picks READ picks NOTIFY picksChanged FINAL)
    Q_PROPERTY(QVariantList queued READ queued NOTIFY queuedChanged FINAL)
    Q_PROPERTY(QVariantList album READ album NOTIFY albumChanged FINAL)
    Q_PROPERTY(QVariantList tasks READ tasks NOTIFY tasksChanged FINAL)
    Q_PROPERTY(QVariantList helpers READ helpers NOTIFY helpersChanged FINAL)
    Q_PROPERTY(QVariantMap facts READ facts NOTIFY factsChanged FINAL)
    Q_PROPERTY(QVariantList commands READ commands NOTIFY commandsChanged FINAL)
    Q_PROPERTY(QVariantList settings READ settings NOTIFY settingsChanged FINAL)
    Q_PROPERTY(QVariantList peers READ peers NOTIFY peersChanged FINAL)
    Q_PROPERTY(QString draft READ draft WRITE setDraft NOTIFY draftChanged FINAL)
    Q_PROPERTY(bool literalDraft READ literalDraft NOTIFY draftChanged FINAL)
    Q_PROPERTY(kodosi::DraftAttachments* attachments READ attachments CONSTANT FINAL)
    Q_PROPERTY(bool sending READ sending NOTIFY sendingChanged FINAL)
    Q_PROPERTY(QString refusal READ refusal NOTIFY refusalChanged FINAL)
    Q_PROPERTY(QVariantMap reading MEMBER m_reading FINAL)

public:
    SessionChat(CanvasDocuments& documents, QString sessionId, QObject* parent = nullptr);
    ~SessionChat() override;

    [[nodiscard]] QString sessionId() const { return m_sessionId; }
    [[nodiscard]] QString pipe() const { return m_pipe; }
    [[nodiscard]] bool watched() const { return m_watchers > 0; }
    [[nodiscard]] bool loaded() const { return m_chat.has_value(); }
    [[nodiscard]] ChatTranscript* thread() { return &m_thread; }
    [[nodiscard]] QVariantList lines() const { return m_thread.values(); }
    Q_INVOKABLE [[nodiscard]] kodosi::KeyedListModel* prose(const QString& id) const { return m_thread.prose(id); }
    [[nodiscard]] bool empty() const { return m_empty; }
    [[nodiscard]] QString state() const;
    [[nodiscard]] bool working() const;
    [[nodiscard]] bool canWrite() const;
    [[nodiscard]] QString failure() const { return m_failure; }
    [[nodiscard]] QVariantMap ask() const { return m_ask; }
    [[nodiscard]] bool asking() const;
    [[nodiscard]] bool waitingForAgent() const;
    [[nodiscard]] bool unconfirmed() const;
    [[nodiscard]] QVariantMap picks() const;
    [[nodiscard]] QVariantList queued() const { return m_queued; }
    [[nodiscard]] QVariantList album() const { return m_album; }
    [[nodiscard]] QVariantList tasks() const { return m_tasks; }
    [[nodiscard]] QVariantList helpers() const { return m_helpers; }
    [[nodiscard]] QVariantMap facts() const { return m_facts; }
    [[nodiscard]] QVariantList commands() const { return m_commands; }
    [[nodiscard]] QVariantList settings() const { return m_settings; }
    [[nodiscard]] QVariantList peers() const { return m_peers; }
    [[nodiscard]] QString draft() const;
    [[nodiscard]] bool literalDraft() const { return m_draft.literal; }
    void setDraft(const QString& draft);
    Q_INVOKABLE void write(const QString& words, bool replace = false);
    [[nodiscard]] DraftAttachments* attachments() { return &m_attachments; }
    [[nodiscard]] bool sending() const { return !m_sent.request.isEmpty(); }
    [[nodiscard]] QString refusal() const { return m_refusal; }

    Q_INVOKABLE void watch(bool shown = true);
    Q_INVOKABLE void unwatch(bool shown = true);
    void openIfNeeded();
    void retire();
    void releaseIdleHistory();
    Q_INVOKABLE bool submit();
    void sendAlone(const QString& words, const QString& agent, const QString& incarnation, std::function<void(bool)> done);
    Q_INVOKABLE void answer(quint32 version, const QVariantMap& answer);
    Q_INVOKABLE void pick(quint32 version, int index, const QStringList& values);
    Q_INVOKABLE void unqueue(const QString& id);
    Q_INVOKABLE bool handOff(const QString& sessionId);
    Q_INVOKABLE void stop();
    Q_INVOKABLE void askSettings();
    Q_INVOKABLE void set(const QString& key, const QString& value);
    Q_INVOKABLE [[nodiscard]] QString control(const QString& draft) const;
    Q_INVOKABLE void showFiles(const QStringList& paths);

    void pipeOpened();
    void receive(const QByteArray& frame);
    void lose(const QString& reason);
    void pipeClosed();
    bool answered(const QJsonObject& event);
    void abandonSend(const QString& reason);

signals:
    void threadChanged();
    void stateChanged();
    void asksChanged();
    void picksChanged();
    void queuedChanged();
    void albumChanged();
    void tasksChanged();
    void helpersChanged();
    void factsChanged();
    void commandsChanged();
    void settingsChanged();
    void peersChanged();
    void draftChanged();
    void refusalChanged();
    void sendingChanged();
    void renewed();
    void conversationChanged();

private:
    struct Snapshot {
        QString destination;
        quint64 revision = 0;
        QString state;
        QJsonObject now;
        QJsonObject facts;
        QList<QJsonObject> items;
        QJsonArray rows;
        QJsonArray asks;
        QJsonArray queued;
        QJsonArray tasks;
        QJsonArray helpers;
        QJsonArray commands;
        QJsonArray settings;
        QJsonArray peers;

        QJsonObject* lastItem(const QString& id);
    };
    struct Summary {
        QString said;
        QString folder;
        QStringList shown;
        ChatProse::Lines lines;
    };
    struct Written {
        qsizetype line = 0;
        bool prose = false;
        qsizetype entry = -1;
        bool pending = false;
    };
    struct Reply {
        enum class State { Editing, Sent, Unconfirmed };

        QJsonObject question;
        QVariantMap picks;
        QString words;
        QString submitted;
        State state = State::Editing;

        [[nodiscard]] bool unsent() const { return words != submitted && !words.trimmed().isEmpty(); }
    };
    /// Literal words never run a command, although they start with a slash.
    struct Draft {
        QString text;
        bool literal = false;

        bool operator==(const Draft&) const = default;
        [[nodiscard]] static Draft inserted(const QString& words);
        [[nodiscard]] static Draft stored(const QJsonObject& value);
        [[nodiscard]] QJsonObject json() const;
    };
    /// The same message keeps its id when it is sent again, so nobody gets it twice.
    struct Message {
        QString id;
        Draft draft;
        DraftAttachments::Contents attached;
    };
    struct Sent {
        quint64 draftVersion = 0;
        QString request;
        Draft draft;
        QString draftKey;
    };
    struct Alone {
        QString words;
        QString agent;
        QString incarnation;
        QString request;
        std::function<void(bool)> done;
    };

    [[nodiscard]] static std::optional<Snapshot> snapshotFrom(const QJsonObject& value);
    [[nodiscard]] static bool apply(Snapshot& chat, const QJsonObject& change);
    [[nodiscard]] bool grows(const QJsonArray& changes) const;
    void flushText();
    void changeDraft(Draft draft, bool save = true);
    void followDraft();
    void saveDraft();
    void storeDraft(const QString& key, const QString& operation, QJsonObject fields);
    void finishSend(bool accepted, const QString& reason, bool notSent);
    void refuse(const QString& reason);
    bool request(const QJsonObject& request);
    bool acceptsWords() const;
    bool sendAnswer(const QVariantMap& answer);
    void reconcileReplies(bool snapshot);
    void refreshQuestion();
    void closeIfIdle();
    void renew();
    struct Layout;
    void shape();
    void showControls();
    void setLinked(bool linked);
    void deliverAlone();
    void finishAlone(bool sent);
    KeyedListModel* showProse(const QString& id, const QString& text);
    [[nodiscard]] ChatProse::Lines said(const QString& id, const QString& text);
    [[nodiscard]] QVariantMap shapedAsk(const QJsonObject& ask);
    [[nodiscard]] QVariantMap shapedFacts() const;
    [[nodiscard]] QVariantMap step(const QJsonObject& item);
    [[nodiscard]] QString nowWords() const;

    QPointer<CanvasDocuments> m_documents;
    QString m_sessionId;
    QString m_pipe;
    int m_watchers = 0;
    int m_visible = 0;
    bool m_needsShape = false;
    QString m_destination;
    QVariantMap m_reading;
    std::optional<Snapshot> m_chat;
    bool m_awaitsSnapshot = true;
    bool m_linked = false;
    QString m_failure;
    QList<Reply> m_replies;
    qsizetype m_current = 0;
    QString m_draftKey;
    /// The unsent message that this computer keeps for the conversation that the next frame names.
    QJsonObject m_storedDraft;
    Draft m_draft;
    Message m_message;
    DraftAttachments m_attachments;
    Sent m_sent;
    std::optional<Alone> m_alone;
    QTimer m_aloneWait;
    QString m_refusal;
    QHash<QString, Summary> m_summaries;
    QHash<QString, Written> m_written;
    QStringList m_shownFiles;
    ChatTranscript m_thread;
    bool m_empty = false;
    QVariantMap m_ask;
    quint32 m_askVersion = 0;
    QVariantList m_queued;
    QVariantList m_album;
    QVariantList m_tasks;
    QVariantList m_helpers;
    QVariantMap m_facts;
    QVariantList m_commands;
    QVariantList m_settings;
    QVariantList m_peers;
};

class SessionChats final : public QObject {
    Q_OBJECT

public:
    SessionChats(CanvasDocuments& documents, SessionCatalogModel& sessions, QObject* parent = nullptr);

    Q_INVOKABLE kodosi::SessionChat* chat(const QString& sessionId);
    Q_INVOKABLE [[nodiscard]] static QString modelName(const QString& model, const QVariantMap& models);
    void apply(const QJsonObject& event);
    void abandonPending(const QString& reason);
    void reopenWatched();
    void reset();
    void forgetClosed();
    void pictureFile(const QString& sessionId, const QString& name, bool smallCopy, std::function<void(const QString&)> done);
    Q_INVOKABLE quint32 copyPicture(const QString& sessionId, const QString& name);
    Q_INVOKABLE void cancelPictureCopy(quint32 request);
    Q_INVOKABLE void savePicture(const QString& sessionId, const QString& name);
    Q_INVOKABLE void sendAlone(const QString& request, const QString& sessionId, const QString& incarnation, const QString& agent,
        const QString& words);

signals:
    void pictureCopied(quint32 request);
    void copyReady(const QString& name, const QByteArray& content);
    void aloneSent(const QString& request, bool sent);

private:
    [[nodiscard]] SessionChat* byPipe(const QString& pipe) const;

    CanvasDocuments& m_documents;
    SessionCatalogModel& m_sessions;
    QHash<QString, SessionChat*> m_chats;
    quint32 m_copyRequest = 0;
    QHash<QString, std::function<void(const QString&)>> m_pictureRequests;
};

}
