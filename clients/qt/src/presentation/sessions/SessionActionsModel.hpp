#pragma once

#include "presentation/launcher/LaunchDraft.hpp"
#include "runtime/CommandSink.hpp"

#include <QJsonObject>
#include <QList>
#include <QObject>
#include <QStringList>
#include <QVariantMap>

#include <functional>
#include <utility>

namespace kodosi {
class AccountModel;
class DesktopSettings;
class DevicesModel;
class SessionCatalogModel;
class SessionOpener;
class StageModel;

/// What a person does with sessions: start one, and change one.
class SessionActionsModel final : public QObject {
    Q_OBJECT
    Q_PROPERTY(bool starting READ starting NOTIFY workChanged FINAL)
    Q_PROPERTY(bool sharing READ sharing NOTIFY workChanged FINAL)
    Q_PROPERTY(kodosi::LaunchDraft* draft READ draft CONSTANT FINAL)

public:
    SessionActionsModel(CommandSink& commands, SessionCatalogModel& sessions, StageModel& stage, DesktopSettings& settings,
        AccountModel& account, DevicesModel& devices, SessionOpener& opener);

    [[nodiscard]] bool starting() const;
    [[nodiscard]] bool sharing() const;
    [[nodiscard]] LaunchDraft* draft() { return &m_draft; }
    void setStartSize(std::function<QJsonObject()> startSize) { m_startSize = std::move(startSize); }
    void reset();

    Q_INVOKABLE bool create(const QString& directory, const QString& command, const QString& computer = {}, const QString& name = {});
    /// Starts what the draft of the launcher says. The id that it gives comes back with `launched`.
    Q_INVOKABLE QString launch(const QString& computer, const QString& directory, const QString& projectId,
        const QVariantMap& agent, const QString& install);
    Q_INVOKABLE bool createInFolder(const QString& id);
    Q_INVOKABLE bool createQuick() { return openQuick({}); }
    Q_INVOKABLE bool createSameAgent();
    Q_INVOKABLE bool createOnBranch(const QString& directory, const QString& branch);
    Q_INVOKABLE void suggestBranch();
    /// Goes on with a saved conversation in a new session. How that went comes with `resumed`, and no note says it.
    Q_INVOKABLE void resume(const QString& provider, const QVariantMap& conversation);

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
    void workChanged();
    void asked();
    void launched(const QString& id);
    /// Without a failure the session is there.
    void resumed(const QString& failure);
    void branchSuggested(QString branch);

private:
    CommandSink& m_commands;
    SessionCatalogModel& m_sessions;
    StageModel& m_stage;
    DesktopSettings& m_settings;
    AccountModel& m_account;
    DevicesModel& m_devices;
    SessionOpener& m_opener;
    LaunchDraft m_draft;
    bool m_startsQuick = false;
    std::function<QJsonObject()> m_startSize;

    QString ask(QLatin1StringView type, QJsonObject fields, CommandSink::Answered answered);
    /// Changes a session that this window can reach. False when it cannot.
    bool act(QLatin1StringView type, const QString& id, QJsonObject fields = {}, CommandSink::Answered answered = {});
    bool paste(const QString& id, const QJsonObject& content);
    bool attach(const QString& id, const QString& projectId, CommandSink::Answered answered = {});
    [[nodiscard]] bool owns(const QString& id);

    bool openQuick(const QString& like);
    /// Starts a session. An empty field says nothing. A note reports a failure, unless who asked says it.
    QString start(QJsonObject fields, CommandSink::Answered answered = {}, bool reports = true);
};
}
