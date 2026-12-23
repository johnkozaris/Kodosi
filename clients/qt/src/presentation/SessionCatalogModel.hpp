#pragma once

#include <QHash>
#include <QJsonArray>
#include <QJsonObject>
#include <QObject>
#include <QStringList>
#include <QVariantMap>

#include <optional>

namespace kodosi {
class CommandSink;

/// What the views show of one session. Who reads it hears of this session only, and not of the whole list.
class SessionFacts final : public QObject {
    Q_OBJECT
    Q_PROPERTY(QVariantMap fields READ fields NOTIFY changed FINAL)
public:
    explicit SessionFacts(QObject* parent)
        : QObject(parent)
    {
    }
    [[nodiscard]] QVariantMap fields() const { return m_fields; }
    /// True when they are other ones. The list tells the views, once all of it is new.
    bool take(const QVariantMap& fields);
signals:
    void changed();

private:
    QVariantMap m_fields;
};

/// The sessions that this person can see, as the runtime lists them.
class SessionCatalogModel final : public QObject {
    Q_OBJECT
    Q_PROPERTY(int count READ count NOTIFY countChanged FINAL)
    /// The list as a person sees it: each computer with its folders, and in them the ids of their sessions.
    Q_PROPERTY(QVariantList computers READ computers NOTIFY arranged FINAL)
    /// The sessions of that list, from the first to the last.
    Q_PROPERTY(QStringList ids READ ids NOTIFY arranged FINAL)
    /// The sessions that are not about to end, by their project.
    Q_PROPERTY(QVariantMap ofProject READ ofProject NOTIFY arranged FINAL)
    /// What each friend shares, by the friend.
    Q_PROPERTY(QVariantMap ofFriend READ ofFriend NOTIFY arranged FINAL)
    Q_PROPERTY(QStringList unseen READ unseen NOTIFY attentionChanged FINAL)
    Q_PROPERTY(QVariantMap sending MEMBER m_sending NOTIFY sendingChanged FINAL)
    Q_PROPERTY(bool listed MEMBER m_listed NOTIFY listedChanged FINAL)
    Q_PROPERTY(QVariantList dosiCanvases READ dosiCanvases NOTIFY dosiCanvasesChanged FINAL)
public:
    struct Session {
        QString id;
        QString incarnationId;
        QString name;
        QString kind;
        QString status;
        QString connectionState;
        QString message;
        QString program;
        /// What the session waits for, and the words that say it.
        QString waiting;
        QString attentionText;
        QString workingDirectory;
        QString repositoryDirectory;
        QString ownerUserId;
        QString ownerName;
        QString hostDeviceId;
        QString hostName;
        QString projectId;
        QStringList sharedWith;
        QString restoredFrom;
        QJsonObject canvas;
        /// What the runtime says of it.
        QJsonObject entry;
        bool stalled = false;
        bool isOwner = false;
        bool attention = false;
        bool unread = false;
        bool hidden = false;
        bool dosi = false;
        /// What QML shows of it.
        QVariantMap fields;

        [[nodiscard]] bool local() const;
        [[nodiscard]] bool blocked() const;
        [[nodiscard]] bool closing() const;
        [[nodiscard]] bool away() const;
        /// The app can open it.
        [[nodiscard]] bool canOpen() const { return !blocked() && !closing(); }
        /// It runs on another computer that this one can connect to.
        [[nodiscard]] bool connectable() const { return !local() && !blocked() && live(); }
        /// Its terminal reaches this computer.
        [[nodiscard]] bool connected() const;
        [[nodiscard]] bool canType() const;
        [[nodiscard]] QString computer() const;

    private:
        [[nodiscard]] bool live() const;
    };

    explicit SessionCatalogModel(CommandSink& commands, QObject* parent = nullptr);
    [[nodiscard]] QVariantList computers() const;
    /// The folder of a computer with this id, and the computer as `device`.
    [[nodiscard]] QVariantMap folder(const QString& id) const;
    [[nodiscard]] QStringList ids() const;
    [[nodiscard]] QVariantMap ofProject() const;
    [[nodiscard]] QVariantMap ofFriend() const;
    /// The same object for as long as the app runs, also for a session that is in no list yet or any more.
    Q_INVOKABLE [[nodiscard]] kodosi::SessionFacts* of(const QString& id);
    /// How many sessions run on this computer.
    Q_INVOKABLE [[nodiscard]] int localCount() const;
    [[nodiscard]] QVariantList dosiCanvases() const;
    [[nodiscard]] QStringList attention() const { return m_attention; }
    [[nodiscard]] QStringList unseen() const { return m_unseen; }
    [[nodiscard]] int count() const { return static_cast<int>(m_sessions.size()); }
    /// No session is missing now.
    [[nodiscard]] bool complete() const { return m_complete; }

    [[nodiscard]] const QList<Session>& all() const { return m_sessions; }
    /// The sessions and Dosi's canvases.
    [[nodiscard]] QList<const Session*> canvasOwners() const;
    /// Until the next event of the runtime.
    [[nodiscard]] const Session* session(const QString& id) const;
    /// The one canvas of Dosi on a device, or on this computer.
    [[nodiscard]] const Session* dosiCanvas(const QString& device) const;
    [[nodiscard]] QString ownRestart(const QString& id) const;
    Q_INVOKABLE [[nodiscard]] static QString folderName(const QString& path);
    Q_INVOKABLE [[nodiscard]] static QVariantMap signNamed(const QString& form);

    [[nodiscard]] QStringList visible() const;
    Q_INVOKABLE void setVisible(const QString& id, bool visible);
    /// Puts the sessions of a folder in this order.
    Q_INVOKABLE void arrange(const QString& folder, const QStringList& ids);
    /// Puts the folders of a computer in this order.
    Q_INVOKABLE void arrangeFolders(const QStringList& ids);
    void reset();
signals:
    /// The list or a name in it is another one.
    void arranged();
    void countChanged();
    /// Every session was named once, so an empty list means that there is none.
    void listedChanged();
    /// The runtime sent its list.
    void received();
    /// The sessions of the account before are gone, and the new list is not here yet.
    void forgotten();
    void dosiCanvasesChanged();
    void attentionChanged();
    void visibleChanged();
    void sendingChanged();
    void sendFailed(const QString& sessionId, const QString& message);

private:
    CommandSink& m_commands;
    QList<Session> m_sessions;
    QList<Session> m_dosiCanvases;
    QJsonArray m_computers;
    /// The order that the person chose, until the runtime has it.
    QStringList m_arrangement;
    mutable std::optional<QVariantList> m_shown;
    QStringList m_attention;
    QStringList m_unseen;
    QVariantMap m_sending;
    QHash<QString, int> m_views;
    QHash<QString, SessionFacts*> m_facts;
    bool m_complete = false;
    bool m_listed = false;
    [[nodiscard]] static Session read(const QJsonObject& entry);
    [[nodiscard]] static QVariantMap fieldsOf(const Session& session, const QJsonObject& entry);
    [[nodiscard]] static QString signLabel(const QString& form);
    [[nodiscard]] static QString placeLabel(const QJsonObject& place);
    void receive(const QJsonObject& event);
    void receiveFile(const QJsonObject& event);
    void arrange(QLatin1StringView operation, QJsonObject fields, const QStringList& ids);
    void setListed(bool listed);
    void tellViews();
};

}
