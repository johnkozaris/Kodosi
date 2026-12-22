#pragma once

#include "app/DeepLinkRouter.hpp"
#include "presentation/LaunchDraft.hpp"
#include "presentation/TerminalTypeAhead.hpp"
#include "runtime/CommandSink.hpp"

#include <QDeadlineTimer>
#include <QHash>
#include <QJsonObject>
#include <QList>
#include <QObject>
#include <QStringList>
#include <QVariantMap>

#include <functional>
#include <optional>
#include <utility>

class QJSValue;
Q_MOC_INCLUDE("QJSValue")

namespace kodosi {
class AccountModel;
class DesktopSettings;
class DesktopStateModel;
class DevicesModel;
class ProjectsModel;
class SessionCatalogModel;

/// What a person does with sessions: open one, start one, and change one.
class SessionActionsModel final : public QObject {
    Q_OBJECT
    Q_PROPERTY(bool busy READ busy NOTIFY busyChanged FINAL)
    Q_PROPERTY(kodosi::LaunchDraft* draft READ draft CONSTANT FINAL)

public:
    SessionActionsModel(CommandSink& commands, SessionCatalogModel& sessions, DesktopStateModel& desktop, DesktopSettings& settings,
        AccountModel& account, DevicesModel& devices, ProjectsModel& projects);

    [[nodiscard]] bool busy() const;
    [[nodiscard]] LaunchDraft* draft() { return &m_draft; }
    void setStartSize(std::function<QJsonObject()> startSize) { m_startSize = std::move(startSize); }

    Q_INVOKABLE bool activate(const QString& sessionId);
    Q_INVOKABLE bool activateInProject(const QString& sessionId);
    Q_INVOKABLE bool minimize(const QString& sessionId);
    /// Opens the session of a notification, also when the list that names it is still on its way.
    void openNotified(const QString& sessionId, const QString& activationToken);
    void route(const DeepLinkDestination& destination);
    /// Opens a remote session without a tile, as Dosi's canvas is one.
    bool openRemote(const QString& sessionId, bool quiet = false);
    void release(const QString& sessionId);
    /// Opens the next session that a link asked for.
    void activatePendingLink();
    void reset(bool clearLinks);

    Q_INVOKABLE bool create(const QString& directory, const QString& command, const QString& computer = {}, const QString& name = {});
    /// Starts what the draft of the launcher says. The id that it gives comes back with `launched`.
    Q_INVOKABLE QString launch(const QString& computer, const QString& directory, const QString& projectId,
        const QVariantMap& agent, const QString& install);
    Q_INVOKABLE bool createInFolder(const QString& key);
    Q_INVOKABLE bool createQuick() { return openQuick({}); }
    Q_INVOKABLE bool createSameAgent();
    Q_INVOKABLE bool createOnBranch(const QString& directory, const QString& branch);
    Q_INVOKABLE void suggestBranch();
    Q_INVOKABLE bool resume(const QString& provider, const QString& nativeConversationId, const QString& workingDirectory);
    Q_INVOKABLE void giveTypedKeys(const QString& sessionId, QObject* target, const QJSValue& accepts);

    Q_INVOKABLE bool close(const QString& sessionId);
    Q_INVOKABLE bool hide(const QString& sessionId) { return act(QLatin1StringView("session.hide"), sessionId); }
    Q_INVOKABLE bool rename(const QString& sessionId, const QString& name);
    Q_INVOKABLE bool continueTask(const QString& sessionId) { return act(QLatin1StringView("session.continue"), sessionId); }
    Q_INVOKABLE bool showChanges(const QString& sessionId) { return act(QLatin1StringView("session.changes"), sessionId); }
    Q_INVOKABLE bool changeAgent(const QString& sessionId, const QVariantMap& change);
    Q_INVOKABLE bool input(const QString& sessionId, const QString& text);
    Q_INVOKABLE bool pastePicture(const QString& sessionId, const QString& path);
    Q_INVOKABLE bool pasteFiles(const QString& sessionId, const QStringList& paths);
    Q_INVOKABLE void pickFace(const QString& sessionId, const QString& face);
    Q_INVOKABLE void markUnread(const QString& sessionId, bool unread);
    Q_INVOKABLE bool share(const QString& sessionId, const QStringList& userIds, const QStringList& expectedUserIds = {});
    Q_INVOKABLE bool leave(const QString& sessionId) { return act(QLatin1StringView("session.leave"), sessionId); }
    Q_INVOKABLE bool attachProject(const QString& sessionId, const QString& projectId);
    Q_INVOKABLE bool dropOnProject(const QString& sessionId, const QString& projectId);

signals:
    void busyChanged();
    void asked();
    void launched(const QString& id);
    void branchSuggested(QString branch);
    void activated(QString sessionId);

private:
    CommandSink& m_commands;
    SessionCatalogModel& m_sessions;
    DesktopStateModel& m_desktop;
    DesktopSettings& m_settings;
    AccountModel& m_account;
    DevicesModel& m_devices;
    ProjectsModel& m_projects;
    std::optional<DeepLinkDestination> m_activeLink;
    struct NotifiedSession {
        QString sessionId;
        QDeadlineTimer until;
        bool listShown = false;
    };
    std::optional<NotifiedSession> m_notified;
    QList<DeepLinkDestination> m_links;
    /// New sessions of a project that the list does not name yet.
    QHash<QString, QString> m_projectCreations;
    LaunchDraft m_draft;
    TerminalTypeAhead m_typeAhead;
    std::function<QJsonObject()> m_startSize;

    QString ask(QLatin1StringView type, QJsonObject fields, CommandSink::Answered answered);
    /// Changes a session that this window can reach. False when it cannot.
    bool act(QLatin1StringView type, const QString& id, QJsonObject fields = {}, CommandSink::Answered answered = {});
    bool paste(const QString& id, const QJsonObject& content);
    bool attach(const QString& id, const QString& projectId, CommandSink::Answered answered = {});
    [[nodiscard]] bool owns(const QString& id);

    bool openQuick(const QString& like);
    /// Starts a session. An empty field says nothing.
    QString start(QJsonObject fields, CommandSink::Answered answered = {});
    void completeCreation(const QString& sessionId, const QString& projectId);

    [[nodiscard]] bool opening(const QString& sessionId) const;
    bool activateSession(const QString& sessionId, bool inProject);
    void showInProject(const QString& sessionId, const QString& projectId);
    void dropRemote(const QString& sessionId);
    void showNotified();
};
}
