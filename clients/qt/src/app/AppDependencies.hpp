#pragma once

#include "app/AppActivation.hpp"
#include "app/ApplicationLifecycleModel.hpp"
#include "canvas/CanvasWeb.hpp"
#include "platform/DesktopFileIntegration.hpp"
#include "platform/DesktopTray.hpp"
#include "platform/Presence.hpp"
#include "platform/SessionNotifications.hpp"
#include "platform/System.hpp"
#include "presentation/AppWindows.hpp"
#include "presentation/Link.hpp"
#include "presentation/Notes.hpp"
#include "presentation/WorkbenchModel.hpp"
#include "presentation/Workspace.hpp"
#include "presentation/canvas/CanvasDocuments.hpp"
#include "presentation/canvas/CanvasFiles.hpp"
#include "presentation/canvas/CanvasModel.hpp"
#include "presentation/chat/ChatProse.hpp"
#include "presentation/chat/SessionChats.hpp"
#include "presentation/launcher/AgentLauncherModel.hpp"
#include "presentation/providers/ConversationHistoryModel.hpp"
#include "presentation/providers/ProviderFilesModel.hpp"
#include "presentation/sessions/SessionCatalogModel.hpp"
#include "presentation/sessions/SessionTilingLayoutModel.hpp"
#include "presentation/sessions/StageModel.hpp"
#include "presentation/settings/AppearanceModel.hpp"
#include "presentation/settings/BrowserSettingsModel.hpp"
#include "presentation/settings/DesktopSettings.hpp"
#include "presentation/settings/ScreenSharingModel.hpp"
#include "presentation/settings/ShortcutsModel.hpp"
#include "runtime/RuntimeBridge.hpp"
#include "terminal/TerminalSessionRegistry.hpp"
#include "terminal/TerminalSurfaceController.hpp"
#ifdef Q_OS_LINUX
#include "platform/linux/PackageUpdate.hpp"
#else
#include "platform/windows/PackageUpdate.hpp"
#endif

#include <QObject>
#include <QQmlApplicationEngine>
#include <QSettings>
#include <QSize>
#include <QString>

#include <functional>
#include <memory>
#include <optional>

namespace kodosi {

/// The parts of the app, and how they follow each other. Each part stands after those that it needs.
class AppDependencies final : public QObject {
public:
    using Preferences = std::function<std::unique_ptr<QSettings>()>;

    AppDependencies(const Preferences& preferences, DesktopSettings& settings, const QString& executable);

    [[nodiscard]] ApplicationLifecycleModel& lifecycle() { return m_lifecycle; }
    /// Starts the runtime and shows the window. False when the views do not load.
    [[nodiscard]] bool open(std::optional<QSize> size, bool minimized);
    /// The person started the app again, or opened a link or a notification of it.
    void activate(const AppActivation& activation);

private:
    DesktopSettings& m_settings;
    TerminalSessionRegistry m_terminalSessions;
    RuntimeBridge m_runtime { m_terminalSessions };
    ApplicationLifecycleModel m_lifecycle { m_runtime };
    SessionCatalogModel m_sessions { m_runtime };
    Links m_links;
    CanvasModel m_canvas { m_runtime, m_sessions, m_links };
    CanvasFiles m_canvasFiles { m_runtime, m_sessions };
    std::unique_ptr<QSettings> m_windowSettings;
    AppWindows m_windows { *m_windowSettings };
    StageModel m_stage { *m_windowSettings, m_sessions, m_canvas, m_windows };
    WorkbenchModel m_workbench { *m_windowSettings, m_sessions };
    Workspace m_workspace { m_runtime, m_sessions, m_canvas, m_stage, m_workbench, m_windows, m_settings };
    BrowserSettingsModel m_browserSettings { m_runtime };
    ScreenSharingModel m_screenSharing { m_runtime };
    CanvasDocuments m_documents { m_runtime, m_runtime, m_sessions };
    SessionChats m_chats { m_runtime, m_documents, m_sessions };
    ChatProse m_prose;
    CanvasWeb m_canvasWeb { m_canvasFiles };
    Notes m_notes { m_runtime, m_canvasWeb.available() };
    ConversationHistoryModel m_history { m_runtime };
    ProviderFilesModel m_providerFiles { m_runtime };
    AgentLauncherModel m_launcher { m_runtime };
    AppearanceModel m_appearance { m_settings };
    ShortcutsModel m_shortcuts;
    DesktopFileIntegration m_files;
    SessionTilingLayoutModel m_tiling;
    SystemNotificationDriver m_notificationDriver;
    SessionNotifications m_notifications { m_runtime, m_sessions, m_notificationDriver };
    SystemPresenceSource m_presenceSource;
    PresenceReporter m_presence { m_runtime, m_presenceSource };
    TerminalSurfaceController m_surfaces { m_terminalSessions, m_runtime, m_sessions };
    DesktopTray m_tray { m_settings };
    std::unique_ptr<QQmlApplicationEngine> m_engine;
    PackageUpdate m_update;

    void followSettings();
    void followStage();
    void followPresence();
    void followRuntime();
    void joinFiles();
    void joinDesktop();
    void followUpdate(const QString& executable);
    void provideViews();
};

}
