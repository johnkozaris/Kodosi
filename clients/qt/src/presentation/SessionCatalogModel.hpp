#pragma once

#include <QHash>
#include <QJsonObject>
#include <QObject>
#include <QStringList>
#include <QVariantMap>

#include <optional>

namespace kodosi {
class CommandSink;

/// The sessions that this person can see, as the runtime lists them.
class SessionCatalogModel final : public QObject {
    Q_OBJECT
    Q_PROPERTY(int count READ count NOTIFY countChanged FINAL)
    Q_PROPERTY(QVariantList folderGroups READ folderGroups NOTIFY changed FINAL)
    Q_PROPERTY(QVariantList sessions READ sessions NOTIFY changed FINAL)
    Q_PROPERTY(QVariantList listedSessions READ listedSessions NOTIFY changed FINAL)
    Q_PROPERTY(QStringList unseen READ unseen NOTIFY attentionChanged FINAL)
    Q_PROPERTY(QVariantMap sending MEMBER m_sending NOTIFY sendingChanged FINAL)
    Q_PROPERTY(AuthorityState authorityState MEMBER m_state NOTIFY authorityStateChanged FINAL)
    Q_PROPERTY(QString authorityError MEMBER m_error NOTIFY authorityStateChanged FINAL)
    Q_PROPERTY(QVariantList dosiCanvases READ dosiCanvases NOTIFY dosiCanvasesChanged FINAL)
public:
    enum AuthorityState { Loading, Loaded, Failed };
    Q_ENUM(AuthorityState)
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
        bool repository = false;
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
    [[nodiscard]] QVariantList folderGroups() const;
    [[nodiscard]] QVariantList sessions() const;
    [[nodiscard]] QVariantList listedSessions() const;
    [[nodiscard]] QVariantList dosiCanvases() const;
    [[nodiscard]] QStringList attention() const { return m_attention; }
    [[nodiscard]] QStringList unseen() const { return m_unseen; }
    [[nodiscard]] int count() const { return static_cast<int>(m_sessions.size()); }
    [[nodiscard]] bool hasAuthoritativeSnapshot() const { return m_state == Loaded; }

    [[nodiscard]] const QList<Session>& all() const { return m_sessions; }
    /// The sessions and Dosi's canvases.
    [[nodiscard]] QList<const Session*> canvasOwners() const;
    /// Until the next event of the runtime.
    [[nodiscard]] const Session* session(const QString& id) const;
    /// The one canvas of Dosi on a device, or on this computer.
    [[nodiscard]] const Session* dosiCanvas(const QString& device) const;
    [[nodiscard]] QString ownRestart(const QString& id) const;
    Q_INVOKABLE [[nodiscard]] QVariantMap presentationForSession(const QString& id) const;
    Q_INVOKABLE [[nodiscard]] static QString folderName(const QString& path);
    Q_INVOKABLE [[nodiscard]] static QVariantMap signNamed(const QString& form);

    [[nodiscard]] QStringList visible() const;
    Q_INVOKABLE void setVisible(const QString& id, bool visible);
    void setFolderOrder(const QStringList& order);
    /// Shows the sessions in this order. The runtime keeps it, or they go back.
    Q_INVOKABLE void arrange(const QStringList& ids);
    void refresh();
    void reset();
signals:
    void changed();
    void countChanged();
    void authorityStateChanged();
    void authoritativeSnapshotApplied();
    void dosiCanvasesChanged();
    void attentionChanged();
    void visibleChanged();
    void sendingChanged();
    void sendFailed(const QString& sessionId, const QString& message);
    void sessionsHidden(const QStringList& sessionIds);

private:
    CommandSink& m_commands;
    QList<Session> m_sessions;
    QList<Session> m_dosiCanvases;
    QStringList m_folderOrder;
    QStringList m_arrangement;
    QStringList m_arrangedFrom;
    mutable std::optional<QVariantList> m_groups;
    QStringList m_attention;
    QStringList m_unseen;
    QVariantMap m_sending;
    QHash<QString, int> m_views;
    AuthorityState m_state = Loading;
    QString m_error;
    [[nodiscard]] static Session read(const QJsonObject& entry);
    [[nodiscard]] static QVariantMap fieldsOf(const Session& session, const QJsonObject& entry);
    [[nodiscard]] static QString sign(const QString& waiting, const QJsonObject& report);
    [[nodiscard]] static QString signLabel(const QString& form);
    [[nodiscard]] static QString placeLabel(const QJsonObject& place);
    void receive(const QJsonObject& event);
    void receiveFile(const QJsonObject& event);
    void reorder(const QStringList& ids);
    void setState(AuthorityState state, const QString& error = {});
    void publish();
};

}
