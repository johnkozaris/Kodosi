#pragma once

#include "presentation/LaunchDraft.hpp"
#include "presentation/TypeAhead.hpp"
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
    /// Without a project, the open one shows it.
    Q_INVOKABLE bool activateInProject(const QString& sessionId, const QString& projectId = {});
    /// Opens the next session on the stage, or the one before.
    Q_INVOKABLE void activateNext(int offset);
    Q_INVOKABLE bool minimize(const QString& sessionId);
    /// Opens the session of a notification, also when the list that names it is still on its way.
    void openNotified(const QString& sessionId, const QString& activationToken);
    /// Connects a session of another computer. It needs no tile, as Dosi's canvas has none.
    bool openRemote(const QString& sessionId);
    void release(const QString& sessionId);
    void reset();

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
    /// The person picked the session, so it takes the keyboard.
    void activated(const QString& sessionId);

private:
    CommandSink& m_commands;
    SessionCatalogModel& m_sessions;
    DesktopStateModel& m_desktop;
    DesktopSettings& m_settings;
    AccountModel& m_account;
    DevicesModel& m_devices;
    ProjectsModel& m_projects;
    struct NotifiedSession {
        QString sessionId;
        QDeadlineTimer until;
        bool listShown = false;
    };
    std::optional<NotifiedSession> m_notified;
    /// The sessions that the window shows as soon as the list names them, and the project of each.
    QHash<QString, QString> m_awaited;
    LaunchDraft m_draft;
    TypeAhead m_typeAhead;
    bool m_startsQuick = false;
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
    void showWhenListed(const QString& sessionId, const QString& projectId = {});
    void showAwaited();

    [[nodiscard]] bool opening(const QString& sessionId) const;
    bool show(const QString& sessionId, bool inProject);
    /// Gives the session the keyboard, and what the person types until it has it.
    void giveKeyboard(const QString& sessionId);
    void dropRemote(const QString& sessionId);
    void showNotified();
};
}
