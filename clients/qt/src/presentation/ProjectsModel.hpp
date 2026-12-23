#pragma once

#include "presentation/UnsentWords.hpp"
#include "runtime/CommandSink.hpp"

#include <QHash>
#include <QJsonObject>
#include <QObject>
#include <QStringList>
#include <QVariantList>
#include <QVariantMap>

#include <functional>
#include <optional>

namespace kodosi {
class AccountModel;
class DesktopStateModel;
class SessionCatalogModel;

/// The projects of the account, and the one that the window shows with its conversation, tasks and repositories.
class ProjectsModel final : public QObject {
    Q_OBJECT
    Q_PROPERTY(bool busy READ busy NOTIFY busyChanged FINAL)
    Q_PROPERTY(QVariantList projects READ projects NOTIFY catalogChanged FINAL)
    Q_PROPERTY(QVariantList invitations MEMBER m_invitations NOTIFY catalogChanged FINAL)
    Q_PROPERTY(bool catalogTruncated MEMBER m_catalogTruncated NOTIFY catalogChanged FINAL)
    Q_PROPERTY(QStringList unreadProjects READ unreadProjects NOTIFY catalogChanged FINAL)
    Q_PROPERTY(QString selectedProjectId READ selectedProjectId NOTIFY selectionChanged FINAL)
    Q_PROPERTY(QVariantMap selectedProject MEMBER m_selected NOTIFY selectionChanged FINAL)
    Q_PROPERTY(QVariantList members MEMBER m_members NOTIFY selectionChanged FINAL)
    Q_PROPERTY(QStringList sessionIds MEMBER m_sessionIds NOTIFY selectionChanged FINAL)
    Q_PROPERTY(QVariantMap content READ content NOTIFY contentChanged FINAL)
    Q_PROPERTY(QVariantList messages READ messages NOTIFY messagesChanged FINAL)
    /// The message that the person writes in the project that is open.
    Q_PROPERTY(kodosi::UnsentWords* message READ message NOTIFY selectionChanged FINAL)
    /// What the person left in each project: their drafts, their place and what they have not seen.
    Q_PROPERTY(QVariantMap presentation READ presentation NOTIFY presentationChanged FINAL)
    Q_PROPERTY(QVariantMap issuesByRepository MEMBER m_issuesByRepository NOTIFY issuesChanged FINAL)
    Q_PROPERTY(QVariantMap repositoryChoices READ repositoryChoices NOTIFY repositoryChoicesChanged FINAL)

public:
    ProjectsModel(CommandSink& commands, SessionCatalogModel& sessions, DesktopStateModel& desktop, AccountModel& account);

    [[nodiscard]] static bool validName(const QString& name);
    [[nodiscard]] bool busy() const;
    [[nodiscard]] QVariantList projects() const { return m_projects; }
    [[nodiscard]] QStringList unreadProjects() const;
    [[nodiscard]] QString selectedProjectId() const { return m_selectedId; }
    [[nodiscard]] QStringList sessionIds() const { return m_sessionIds; }
    [[nodiscard]] QVariantMap content() const { return m_memberships.value(m_selectedId).content; }
    [[nodiscard]] QVariantList messages() const { return m_messages; }
    [[nodiscard]] UnsentWords* message() const { return m_unsent.value(m_selectedId); }
    [[nodiscard]] QVariantMap presentation() const { return m_presentations.value(m_selectedId); }
    [[nodiscard]] QVariantMap repositoryChoices() const { return m_repositoryChoices; }

    Q_INVOKABLE void setPresentation(const QString& key, const QVariant& value);
    void followTerminal(const QString& replaced, const QString& id);
    /// The person sees the project that is open, and everything new in it.
    void show(const QString& id);

    Q_INVOKABLE void create(const QString& name);
    Q_INVOKABLE void open(const QString& id);
    Q_INVOKABLE void rename(const QString& name);
    Q_INVOKABLE void remove();
    Q_INVOKABLE void leave();
    Q_INVOKABLE void invite(const QString& userId);
    Q_INVOKABLE void removeMember(const QString& userId);
    Q_INVOKABLE void acceptInvitation(const QString& id);
    Q_INVOKABLE void declineInvitation(const QString& id);
    Q_INVOKABLE void markUnread(const QString& projectId, bool unread);
    Q_INVOKABLE void copyAgentInstructions();

    /// Does something in the project that is open. The type names it, as the runtime does.
    Q_INVOKABLE void act(const QVariantMap& action);
    /// Posts the message that the person wrote.
    Q_INVOKABLE void post();
    /// Makes a task of the draft in the Tasks tab.
    Q_INVOKABLE void submitTask(const QVariantMap& action);
    Q_INVOKABLE void listRepositories();
    void reset();

    std::function<bool()> isFront;

signals:
    void busyChanged();
    void asked();
    void contentChanged();
    void messagesChanged();
    void issuesChanged();
    void presentationChanged();
    void created(const QString& projectId);
    void catalogChanged();
    void selectionChanged();
    void repositoryChoicesChanged();

private:
    struct Membership {
        QVariantMap content;
        quint64 seen = 0;
        /// The older page that is on its way, and the messages before it that changed meanwhile.
        struct Earlier {
            quint64 before = 0;
            QVariantMap replacements;
        };
        std::optional<Earlier> earlier;
    };

    CommandSink& m_commands;
    SessionCatalogModel& m_sessions;
    DesktopStateModel& m_desktop;
    AccountModel& m_account;
    QVariantList m_projects;
    QVariantList m_invitations;
    bool m_catalogTruncated = false;
    bool m_listed = false;
    QString m_selectedId;
    QVariantMap m_selected;
    QVariantList m_members;
    QStringList m_sessionIds;
    QVariantList m_messages;
    QVariantMap m_issuesByRepository;
    QVariantMap m_repositoryChoices;
    QHash<QString, Membership> m_memberships;
    QHash<QString, QVariantMap> m_presentations;
    QHash<QString, UnsentWords*> m_unsent;
    QString m_reading;

    [[nodiscard]] static QString idOf(const QVariant& entry);
    /// What someone does in a project, for a command that says so.
    [[nodiscard]] static QString kindOf(const QJsonObject& fields);
    /// Two states of a project as one. A page of earlier messages never replaces what is newer.
    [[nodiscard]] static QVariantMap merged(const QVariantMap& previous, QVariantMap next, bool earlier);
    QString ask(QLatin1StringView type, QJsonObject fields, CommandSink::Answered answered);
    /// Changes the project that is open.
    void change(QLatin1StringView type, QJsonObject fields = {}, std::function<void(const QString& projectId)> done = {});
    QString askAct(const QVariantMap& action, CommandSink::Answered answered);
    void submit(const QVariantMap& action, std::function<void(QVariantMap& view)> done);
    void read(quint64 before);
    void loadIssues(const QString& repository);
    void applyCatalog(const QJsonObject& event);
    void applyContent(const QVariantMap& content, bool earlier);
    void countUnread(QVariantMap& view, const QVariantMap& previous, const QVariantMap& content) const;
    void retire(const QString& id);
    void clearSelection();
    void refreshSessions();
    void refreshMessages();
    [[nodiscard]] bool onScreen() const;
    [[nodiscard]] bool watching(const QString& projectId) const;
    void readWatched();
    void see(const QString& projectId, bool startedReading);
    void seeSection();
};
}
