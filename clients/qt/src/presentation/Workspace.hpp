#pragma once

#include "presentation/account/AccountModel.hpp"
#include "presentation/account/DevicesModel.hpp"
#include "presentation/dosi/DosiModel.hpp"
#include "presentation/people/PeopleModel.hpp"
#include "presentation/projects/ProjectsModel.hpp"
#include "presentation/sessions/SessionActionsModel.hpp"
#include "presentation/sessions/SessionOpener.hpp"
#include "presentation/people/SharingModel.hpp"
#include "runtime/CommandSink.hpp"

#include <QList>
#include <QObject>
#include <QString>
#include <QStringList>
#include <QUrl>

#include <optional>
#include <tuple>

namespace kodosi {
class AppWindows;
class CanvasModel;
class DesktopSettings;
class SessionCatalogModel;
class StageModel;
class WorkbenchModel;

/// The signed-in window: what belongs to the account, and what the person has in front of them.
class Workspace final : public QObject {
    Q_OBJECT
    Q_PROPERTY(QString error READ error NOTIFY errorChanged FINAL)

public:
    Workspace(CommandSink& commands, SessionCatalogModel& sessions, CanvasModel& canvas, StageModel& stage,
        WorkbenchModel& workbench, AppWindows& windows, DesktopSettings& settings);

    [[nodiscard]] QString error() const { return m_error; }
    [[nodiscard]] AccountModel& account() { return m_account; }
    [[nodiscard]] PeopleModel& people() { return m_people; }
    [[nodiscard]] DevicesModel& devices() { return m_devices; }
    [[nodiscard]] ProjectsModel& projects() { return m_projects; }
    [[nodiscard]] SessionOpener& opener() { return m_opener; }
    [[nodiscard]] SessionActionsModel& sessionActions() { return m_sessionActions; }
    [[nodiscard]] DosiModel& dosi() { return m_dosi; }
    [[nodiscard]] SharingModel& sharing() { return m_sharing; }

    Q_INVOKABLE void clearError() { setError({}); }
    void setTerminalLook(const QString& look);

    /// The session the person works in: the one a command acts on.
    Q_INVOKABLE [[nodiscard]] QString frontSessionId() const;
    /// Opens the canvas beside a session where that session is shown: in its project's page or on the stage.
    Q_INVOKABLE void openCanvas(const QString& sessionId, const QString& section = {});
    Q_INVOKABLE void closeCanvas(const QString& sessionId);
    Q_INVOKABLE [[nodiscard]] bool canvasOpen(const QString& sessionId) const;
    Q_INVOKABLE void addFiles(const QString& sessionId, const QList<QUrl>& files);

signals:
    void errorChanged();
    /// The host answers. After this many seconds without input a person is away.
    void hostReady(int awaySeconds);

private:
    CommandSink& m_commands;
    SessionCatalogModel& m_sessions;
    CanvasModel& m_canvas;
    StageModel& m_stage;
    WorkbenchModel& m_workbench;
    AppWindows& m_windows;
    DesktopSettings& m_settings;
    AccountModel m_account;
    PeopleModel m_people;
    DevicesModel m_devices;
    ProjectsModel m_projects;
    SessionOpener m_opener;
    SessionActionsModel m_sessionActions;
    DosiModel m_dosi;
    SharingModel m_sharing;
    QString m_error;
    QString m_terminalLook;
    QString m_viewedDosiCanvas;
    /// What the person has before them.
    struct Visible {
        QStringList sessionIds;
        bool dosi = false;
        QString project;
        bool watching = false;
        bool onScreen = false;
        bool operator==(const Visible&) const = default;
    };
    /// What this host knows of the window. It is gone with the host.
    struct Told {
        std::optional<Visible> visible;
        QString look;
        bool restored = false;
    };
    std::optional<Told> m_told;

    void setError(const QString& error);
    void welcome(const QJsonObject& event);
    void followSignIn(const QString& before);
    void forgetAccount();
    /// Brings the sessions back that ran when this computer stopped.
    void restoreSessions();
    void reportScreen();
    void reportLook();
    [[nodiscard]] bool shownInProject(const QString& sessionId) const;
    void followCanvas();
    void viewDosiCanvas();
    void followDosiCanvas();
};
}
