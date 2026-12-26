#pragma once

#include "presentation/chat/ChatPage.hpp"
#include "presentation/chat/ChatProse.hpp"
#include "presentation/chat/ChatSnapshot.hpp"
#include "presentation/chat/DraftAttachments.hpp"
#include "presentation/chat/UnsentWords.hpp"
#include "runtime/CommandSink.hpp"

#include <QByteArray>
#include <QHash>
#include <QJsonArray>
#include <QJsonObject>
#include <QObject>
#include <QPointer>
#include <QStringList>
#include <QVariantList>
#include <QVariantMap>

#include <optional>

namespace kodosi {
class Pipes;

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
    Q_PROPERTY(bool canCompose READ canCompose NOTIFY stateChanged FINAL)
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
    Q_PROPERTY(bool answering READ answering NOTIFY draftChanged FINAL)
    Q_PROPERTY(bool canTurnToQuestion READ canTurnToQuestion NOTIFY draftChanged FINAL)
    Q_PROPERTY(bool literalDraft READ literalDraft NOTIFY draftChanged FINAL)
    Q_PROPERTY(kodosi::DraftAttachments* attachments READ attachments CONSTANT FINAL)
    Q_PROPERTY(bool sending READ sending NOTIFY sendingChanged FINAL)
    Q_PROPERTY(QString refusal READ refusal NOTIFY refusalChanged FINAL)
    Q_PROPERTY(QVariantMap reading MEMBER m_reading FINAL)

public:
    SessionChat(CommandSink& runtime, Pipes& pipes, QString sessionId, QObject* parent = nullptr);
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
    /// The chat takes what a person does now: it is connected, and an agent runs in the session.
    [[nodiscard]] bool canWrite() const;
    /// The message box is open. Its words stay on this device until they are sent, so it does not need the connection.
    [[nodiscard]] bool canCompose() const;
    [[nodiscard]] QVariantMap ask() const { return m_ask; }
    [[nodiscard]] bool asking() const;
    [[nodiscard]] bool waitingForAgent() const;
    [[nodiscard]] bool unconfirmed() const;
    [[nodiscard]] QVariantMap picks() const;
    /// The box takes an answer. A message that the person began keeps the box when a question comes, because half a sentence
    /// would answer it. The box turns to the question once the message is sent or emptied, or when the person wants to answer
    /// in words.
    [[nodiscard]] bool answering() const;
    /// A message has the box while the agent asks something that takes words.
    [[nodiscard]] bool canTurnToQuestion() const;
    /// The person wants to answer in words. A message that they began steps aside until the question is closed.
    Q_INVOKABLE void turnToQuestion();
    [[nodiscard]] QString draft() const;
    [[nodiscard]] bool literalDraft() const { return m_unsent.words().literal; }
    void setDraft(const QString& draft);
    Q_INVOKABLE void write(const QString& words, bool replace = false);
    /// Adds words from elsewhere, such as a note, on a line of their own.
    Q_INVOKABLE void begin(const QString& words);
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
    Q_INVOKABLE void answer(quint32 version, const QVariantMap& answer);
    /// An option by its place, or words.
    Q_INVOKABLE void pick(quint32 version, int index, const QVariantList& values);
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
        /// The person turned to the question from a message that they had begun.
        bool turnedTo = false;

        /// The person answers in words, or is about to.
        [[nodiscard]] bool begun() const { return turnedTo || !words.trimmed().isEmpty(); }
        [[nodiscard]] bool unsent() const { return words != submitted && !words.trimmed().isEmpty(); }
    };

    /// Whether an update only brings more words of what the thread shows already. Then these lines are drawn again.
    [[nodiscard]] bool grows(const QJsonObject& update);
    void unreadable();
    void flushText();
    void followDraft();
    void refuse(const QString& reason);
    bool request(const QJsonObject& request);
    /// The question takes its answer here, and not in the terminal.
    bool acceptsWords() const;
    bool sendAnswer(const QVariantMap& answer);
    void reconcileReplies(bool snapshot);
    void refreshQuestion();
    void closeIfIdle();
    void renew();
    void place();
    void shapeSoon();
    void shape();
    /// Keeps what a view shows, and says so when it is something else.
    template <typename Value>
    void show(Value& shown, Value next, void (SessionChat::*changed)());
    /// What shows may be old, until the whole conversation comes again.
    void unlink();

    CommandSink& m_runtime;
    QPointer<Pipes> m_pipes;
    QString m_sessionId;
    QString m_pipe;
    int m_watchers = 0;
    int m_visible = 0;
    bool m_needsShape = false;
    QString m_destination;
    QVariantMap m_reading;
    std::optional<ChatSnapshot> m_chat;
    /// The conversation came over the connection that is open now, so what shows is current.
    bool m_linked = false;
    QString m_failure;
    QList<Reply> m_replies;
    qsizetype m_current = 0;
    /// The unsent message that this computer keeps for the conversation that the next frame names.
    QJsonObject m_keptDraft;
    UnsentWords m_unsent;
    DraftAttachments m_attachments;
    QString m_refusal;
    QHash<QString, ChatLines::Written> m_written;
    QList<ChatRowLines> m_rows;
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
