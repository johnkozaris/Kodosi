#pragma once

#include "presentation/DraftAttachments.hpp"
#include "presentation/chat/ChatPage.hpp"
#include "presentation/chat/ChatProse.hpp"
#include "presentation/chat/ChatSnapshot.hpp"
#include "runtime/CommandSink.hpp"

#include <QByteArray>
#include <QHash>
#include <QJsonArray>
#include <QJsonObject>
#include <QObject>
#include <QPointer>
#include <QStringList>
#include <QTimer>
#include <QVariantList>
#include <QVariantMap>

#include <functional>
#include <memory>
#include <optional>

namespace kodosi {
class CanvasDocuments;

/// The conversation of one session: what its host says, and what the person writes and answers.
class SessionChat final : public QObject {
    Q_OBJECT
    Q_PROPERTY(QString sessionId READ sessionId CONSTANT FINAL)
    Q_PROPERTY(bool loaded READ loaded NOTIFY threadChanged FINAL)
    Q_PROPERTY(kodosi::ChatTranscript* thread READ thread CONSTANT FINAL)
    Q_PROPERTY(bool empty MEMBER m_empty NOTIFY threadChanged FINAL)
    Q_PROPERTY(QString state READ state NOTIFY stateChanged FINAL)
    Q_PROPERTY(bool working READ working NOTIFY stateChanged FINAL)
    Q_PROPERTY(bool canWrite READ canWrite NOTIFY stateChanged FINAL)
    Q_PROPERTY(QString failure MEMBER m_failure NOTIFY stateChanged FINAL)
    Q_PROPERTY(QVariantMap ask READ ask NOTIFY asksChanged FINAL)
    Q_PROPERTY(bool asking READ asking NOTIFY asksChanged FINAL)
    Q_PROPERTY(bool waitingForAgent READ waitingForAgent NOTIFY asksChanged FINAL)
    Q_PROPERTY(bool unconfirmed READ unconfirmed NOTIFY asksChanged FINAL)
    Q_PROPERTY(QVariantMap picks READ picks NOTIFY picksChanged FINAL)
    Q_PROPERTY(QVariantList queued MEMBER m_queued NOTIFY queuedChanged FINAL)
    Q_PROPERTY(QVariantList album MEMBER m_album NOTIFY albumChanged FINAL)
    Q_PROPERTY(QVariantList tasks MEMBER m_tasks NOTIFY tasksChanged FINAL)
    Q_PROPERTY(QVariantList helpers MEMBER m_helpers NOTIFY helpersChanged FINAL)
    Q_PROPERTY(QVariantMap facts MEMBER m_facts NOTIFY factsChanged FINAL)
    Q_PROPERTY(QVariantList commands MEMBER m_commands NOTIFY commandsChanged FINAL)
    Q_PROPERTY(QVariantList settings MEMBER m_settings NOTIFY settingsChanged FINAL)
    Q_PROPERTY(QVariantList peers MEMBER m_peers NOTIFY peersChanged FINAL)
    Q_PROPERTY(QString draft READ draft WRITE setDraft NOTIFY draftChanged FINAL)
    Q_PROPERTY(bool literalDraft READ literalDraft NOTIFY draftChanged FINAL)
    Q_PROPERTY(kodosi::DraftAttachments* attachments READ attachments CONSTANT FINAL)
    Q_PROPERTY(bool sending READ sending NOTIFY sendingChanged FINAL)
    Q_PROPERTY(QString refusal READ refusal NOTIFY refusalChanged FINAL)
    Q_PROPERTY(QVariantMap reading MEMBER m_reading FINAL)

public:
    SessionChat(CommandSink& runtime, CanvasDocuments& documents, QString sessionId, QObject* parent = nullptr);
    ~SessionChat() override;

    [[nodiscard]] QString sessionId() const { return m_sessionId; }
    [[nodiscard]] QString pipe() const { return m_pipe; }
    [[nodiscard]] bool watched() const { return m_watchers > 0; }
    [[nodiscard]] bool loaded() const { return m_chat.has_value(); }
    [[nodiscard]] ChatTranscript* thread() { return &m_thread; }
    [[nodiscard]] QVariantList lines() const { return m_thread.values(); }
    Q_INVOKABLE [[nodiscard]] kodosi::KeyedListModel* prose(const QString& id) const { return m_thread.prose(id); }
    [[nodiscard]] QString state() const;
    [[nodiscard]] bool working() const;
    [[nodiscard]] bool canWrite() const;
    [[nodiscard]] QVariantMap ask() const { return m_ask; }
    [[nodiscard]] bool asking() const;
    [[nodiscard]] bool waitingForAgent() const;
    [[nodiscard]] bool unconfirmed() const;
    [[nodiscard]] QVariantMap picks() const;
    [[nodiscard]] QString draft() const;
    [[nodiscard]] bool literalDraft() const { return m_draft.literal; }
    void setDraft(const QString& draft);
    Q_INVOKABLE void write(const QString& words, bool replace = false);
    [[nodiscard]] DraftAttachments* attachments() { return &m_attachments; }
    [[nodiscard]] bool sending() const { return m_attachments.sending(); }
    [[nodiscard]] QString refusal() const { return m_refusal; }

    Q_INVOKABLE void watch(bool shown = true);
    Q_INVOKABLE void unwatch(bool shown = true);
    void openIfNeeded();
    /// The account is gone, and with it the conversation. A view can still hold on to this for a moment.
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
    /// Words for one agent, which no box shows.
    struct Alone {
        QString words;
        QString agent;
        QString incarnation;
        std::function<void(bool)> done;
        bool sent = false;
    };

    /// Whether an update only brings more words of what the thread shows already. Then these lines are drawn again.
    [[nodiscard]] bool grows(const QJsonObject& update);
    void unreadable();
    void flushText();
    void changeDraft(Draft draft, bool save = true);
    void followDraft();
    void saveDraft();
    void storeDraft(const QString& key, QJsonObject fields);
    /// Ends the message that this draft was, in the conversation with this key.
    void finishSend(const CommandSink::Answer& answer, quint64 version, const Draft& draft, const QString& key);
    void refuse(const QString& reason);
    bool request(const QJsonObject& request);
    bool acceptsWords() const;
    bool sendAnswer(const QVariantMap& answer);
    void reconcileReplies(bool snapshot);
    void refreshQuestion();
    void closeIfIdle();
    void renew();
    void place();
    void shape();
    /// Keeps what a view shows, and says so when it is something else.
    template <typename Value>
    void show(Value& shown, Value next, void (SessionChat::*changed)());
    void setLinked(bool linked);
    void deliverAlone();
    void finishAlone(bool sent);

    CommandSink& m_runtime;
    QPointer<CanvasDocuments> m_documents;
    QString m_sessionId;
    QString m_pipe;
    int m_watchers = 0;
    int m_visible = 0;
    bool m_needsShape = false;
    QString m_destination;
    QVariantMap m_reading;
    std::optional<ChatSnapshot> m_chat;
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
    std::shared_ptr<Alone> m_alone;
    QTimer m_aloneWait;
    QString m_refusal;
    QHash<QString, ChatPage::Written> m_written;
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

}
