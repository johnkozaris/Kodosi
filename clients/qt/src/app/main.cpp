#include "app/AppActivation.hpp"
#include "app/AppLanguage.hpp"
#include "app/ApplicationLifecycleModel.hpp"
#include "app/DeepLinkRouter.hpp"
#include "app/QmlModelTypes.hpp"
#include "canvas/CanvasImages.hpp"
#include "canvas/CanvasWeb.hpp"
#include "logging/QtLogForwarder.hpp"
#include "platform/Presence.hpp"
#include "platform/SessionNotifications.hpp"
#include "runtime/RuntimeBridge.hpp"
#include "presentation/AppearanceModel.hpp"
#include "presentation/CanvasDocuments.hpp"
#include "presentation/chat/ChatImages.hpp"
#include "presentation/chat/ChatProse.hpp"
#include "presentation/chat/SessionChat.hpp"
#include "presentation/CanvasFiles.hpp"
#include "presentation/CanvasModel.hpp"
#include "presentation/ConversationHistoryModel.hpp"
#include "presentation/DesktopSettings.hpp"
#include "presentation/DesktopStateModel.hpp"
#include "presentation/Notes.hpp"
#include "presentation/ProviderFilesModel.hpp"
#include "presentation/SessionCatalogModel.hpp"
#include "presentation/ShortcutsModel.hpp"
#include "presentation/SessionTilingLayoutModel.hpp"
#include "presentation/Workspace.hpp"
#include "platform/DesktopFileIntegration.hpp"
#include "platform/DesktopTray.hpp"
#include "platform/System.hpp"
#include "terminal/TerminalAccessibility.hpp"
#include "terminal/TerminalSessionRegistry.hpp"
#include "terminal/TerminalSurfaceController.hpp"
#include "terminal/TerminalView.hpp"
#include <kodosi_runtime.h>
#include <QApplication>
#include <QDateTime>
#include <QFontDatabase>
#include <QProcess>
#include <QQmlApplicationEngine>
#include <QRegularExpression>
#include <QSettings>
#include <QSystemTrayIcon>
#include <QWindow>
#include <memory>
#include <optional>
#include <utility>
#ifdef Q_OS_LINUX
#include "platform/linux/PackageUpdate.hpp"
#endif
#ifdef Q_OS_WIN
#include "platform/windows/PackageUpdate.hpp"
#include "platform/windows/WindowFrame.hpp"
#include <QFont>
#include <QQuickWindow>
#endif

namespace {

class AppClaim final {
public:
    AppClaim() = default;
    AppClaim(const AppClaim&) = delete;
    AppClaim& operator=(const AppClaim&) = delete;
    ~AppClaim() { release(); }

    void release()
    {
        if (!std::exchange(m_released, true))
            kodosi_close_app();
    }

private:
    bool m_released = false;
};

QString loadFont(const QString& path)
{
    const auto families = QFontDatabase::applicationFontFamilies(QFontDatabase::addApplicationFont(path));
    if (families.isEmpty())
        qWarning().noquote() << "The app could not load the font" << path;
    return families.value(0);
}

QString startFailure()
{
    kodosi_start_failure_t failure {};
    return kodosi_last_start_failure(&failure) == 1 ? QString::fromUtf8(failure.message)
                                                    : QCoreApplication::translate("main", "Kodosi could not start.");
}

}

int main(int argc, char* argv[])
{
#ifdef Q_OS_LINUX
    if (!qEnvironmentVariableIsSet("QT_QPA_PLATFORMTHEME"))
        qputenv("QT_QPA_PLATFORMTHEME", "xdgdesktopportal");
    // Qt WebEngine draws the web view of a second window, as Notes is, black on X11 unless the windows share their OpenGL contexts.
    QCoreApplication::setAttribute(Qt::AA_ShareOpenGLContexts);
#endif
#ifdef Q_OS_WIN
    if (!qEnvironmentVariableIsSet("QT_QPA_PLATFORM"))
        qputenv("QT_QPA_PLATFORM", "windows:altgr");
#endif
    kodosi::CanvasWeb::registerScheme();
    QApplication app(argc, argv);
    for (const auto* style : { "Regular", "Bold", "Italic", "BoldItalic" })
        loadFont(QStringLiteral(":/kodosi/fonts/KodosiNFMono-%1.ttf").arg(QLatin1StringView(style)));
#ifdef Q_OS_WIN
    QFont::insertSubstitutions(
        QStringLiteral("monospace"),
        {QStringLiteral("Cascadia Mono"), QStringLiteral("Consolas")});
#endif
    app.setQuitOnLastWindowClosed(false);
    QCoreApplication::setOrganizationName(QStringLiteral("Kodosi"));
    QCoreApplication::setOrganizationDomain(QStringLiteral("kodosi.com"));
    QCoreApplication::setApplicationName(QStringLiteral("Kodosi"));
    QCoreApplication::setApplicationVersion(QStringLiteral(KODOSI_VERSION));
    kodosi::AppLanguage::install(
        app, kodosi::AppLanguage::resolved(QSettings().value(QStringLiteral("app/language")).toString()));
    kodosi_set_language(kodosi::AppLanguage::current().toUtf8().constData());
    const auto executable = QCoreApplication::applicationFilePath();
#ifdef Q_OS_LINUX
    QGuiApplication::setDesktopFileName(QStringLiteral("com.kodosi.Kodosi"));
#endif
    std::optional<QSize> windowSize;
    kodosi::AppActivation launch { .route = {}, .token = kodosi::takeActivationToken(), .appVersion = {} };
    const auto arguments = app.arguments();
    for (int i = 1; i < arguments.size(); ++i) {
        if (arguments[i] == QStringLiteral("--window-size")) {
            if (i + 1 >= arguments.size())
                return EXIT_FAILURE;
            const auto match
                = QRegularExpression(QStringLiteral("^([0-9]+)x([0-9]+)$")).match(arguments[++i]);
            if (!match.hasMatch() || match.captured(1).toInt() < 820 || match.captured(2).toInt() < 560)
                return EXIT_FAILURE;
            windowSize = QSize(match.captured(1).toInt(), match.captured(2).toInt());
        } else if (!arguments[i].startsWith(QLatin1Char('-'))) {
            if (launch.route)
                return EXIT_FAILURE;
            launch.route = kodosi::DeepLinkRouter::parse(arguments[i]);
        }
    }

    kodosi::AppActivations activations;
    AppClaim claim;
    const char* preferences = nullptr;
    auto role = kodosi_prepare(&kodosi::AppActivations::receive, &activations, &preferences);
    if (role == KODOSI_APP_SECONDARY) {
        const auto json = launch.toJson();
        role = kodosi_forward_activation(
            reinterpret_cast<const uint8_t*>(json.constData()), static_cast<uintptr_t>(json.size()));
        if (role == KODOSI_APP_FORWARDED)
            return EXIT_SUCCESS;
    }
    if (role != KODOSI_APP_OWNER) {
        qCritical().noquote() << startFailure();
        return EXIT_FAILURE;
    }
    const kodosi::QtLogForwarder logs;
    const auto preferencesPath = preferences ? QString::fromUtf8(preferences) : QString();
    const auto settings = [&preferencesPath] {
        if (preferencesPath.isEmpty())
            return std::make_unique<QSettings>();
        auto isolated = std::make_unique<QSettings>(preferencesPath, QSettings::IniFormat);
        isolated->setFallbacksEnabled(false);
        return isolated;
    };
    const auto quietly = [&settings] {
        const auto store = settings();
        const auto restarted = store->value(QStringLiteral("app/reopensQuietly")).toLongLong();
        store->remove(QStringLiteral("app/reopensQuietly"));
        return restarted > 0 && qAbs(QDateTime::currentSecsSinceEpoch() - restarted) < 120;
    }();
    kodosi::AppLanguage::install(
        app, kodosi::AppLanguage::resolved(settings()->value(QStringLiteral("app/language")).toString()));
    kodosi_set_language(kodosi::AppLanguage::current().toUtf8().constData());
    kodosi::TerminalSessionRegistry terminalSessions;
    kodosi::RuntimeBridge runtime(terminalSessions);
    kodosi::ApplicationLifecycleModel lifecycle(runtime);
    kodosi::SessionCatalogModel sessions(runtime);
    kodosi::CanvasModel canvas(runtime, sessions);
    kodosi::CanvasFiles canvasFiles(runtime, sessions);
    kodosi::DesktopStateModel desktop(settings(), sessions, canvas);
    kodosi::DesktopSettings desktopSettings(settings(), QSystemTrayIcon::isSystemTrayAvailable());
    kodosi::Workspace workspace(runtime, sessions, canvas, desktop, desktopSettings);
    kodosi::BrowserSettingsModel browserSettings(runtime);
    kodosi::ScreenSharingModel screenSharing(runtime);
    kodosi::CanvasDocuments documents(runtime, runtime, sessions);
    kodosi::Notes notes(runtime);
    kodosi::SessionChats chats(runtime, documents, sessions);
    kodosi::ChatProse prose;
    kodosi::CanvasWeb canvasWeb(canvasFiles);
    kodosi::ConversationHistoryModel history(runtime);
    kodosi::ProviderFilesModel providerFiles(runtime);
    kodosi::AgentLauncherModel launcher(runtime);
    kodosi::AppearanceModel appearance(settings());
    QString kodosiFamily;
    const QStringList weights { QStringLiteral("Regular"), QStringLiteral("Medium"), QStringLiteral("SemiBold"),
        QStringLiteral("Bold"), QStringLiteral("Heavy") };
    for (const auto& weight : weights) {
        const auto family = loadFont(QStringLiteral(":/kodosi/fonts/KodosiNF-%1.otf").arg(weight));
        if (kodosiFamily.isEmpty())
            kodosiFamily = family;
        if (weight == weights.last())
            appearance.setInitialsFamily(family);
    }
    const auto systemFont = QGuiApplication::font();
    appearance.setFontFamilies(systemFont.family(), kodosiFamily);
    const auto applyAppFont = [&appearance, systemFont] {
        auto font = systemFont;
        font.setFamily(appearance.fontFamily());
        QGuiApplication::setFont(font);
    };
    applyAppFont();
    QObject::connect(&appearance, &kodosi::AppearanceModel::appFontChanged, &appearance, applyAppFont);
    workspace.setTerminalLook(appearance.terminalLook());
    QObject::connect(&appearance, &kodosi::AppearanceModel::terminalLookChanged, &workspace,
        [&] { workspace.setTerminalLook(appearance.terminalLook()); });
    kodosi::ShortcutsModel shortcuts(settings());
    kodosi::TerminalView::setAppKeys(shortcuts.taken());
    QObject::connect(&shortcuts, &kodosi::ShortcutsModel::keysChanged, &shortcuts,
        [&] { kodosi::TerminalView::setAppKeys(shortcuts.taken()); });
    kodosi::DesktopFileIntegration files;
    kodosi::SessionTilingLayoutModel tiling;
    const auto followStage = [&] {
        tiling.setStage(desktop.stagedSessionIds(), desktop.selectedSessionId(), desktop.stageLayoutMode());
    };
    QObject::connect(&desktop, &kodosi::DesktopStateModel::stageChanged, &tiling, followStage);
    followStage();
    workspace.sessionActions().setStartSize([&] {
        const auto* window = QGuiApplication::focusWindow();
        return kodosi::TerminalView::startSize(tiling.nextTerminalSize(), desktopSettings.fontFamily(),
            desktopSettings.fontSize(), desktopSettings.lineHeight(),
            window != nullptr ? window->devicePixelRatio() : qApp->devicePixelRatio());
    });
    kodosi::SystemNotificationDriver notifications;
    kodosi::SessionNotifications sessionNotifications(runtime, sessions, notifications);
    sessionNotifications.setNotifies(desktopSettings.notifies());
    QObject::connect(&desktopSettings, &kodosi::DesktopSettings::settingsChanged, &sessionNotifications,
        [&] { sessionNotifications.setNotifies(desktopSettings.notifies()); });
    lifecycle.setUpdatesAutomatically(desktopSettings.updatesAutomatically());
    QObject::connect(&desktopSettings, &kodosi::DesktopSettings::settingsChanged, &lifecycle,
        [&] { lifecycle.setUpdatesAutomatically(desktopSettings.updatesAutomatically()); });
    kodosi::SystemPresenceSource presenceSource;
    kodosi::PresenceReporter presence(runtime, presenceSource);
    lifecycle.setQuietRestartCheck([&presence] { return presence.quietForRestart(); });
    presence.setActive(QGuiApplication::applicationState() == Qt::ApplicationActive);
    QObject::connect(&app, &QGuiApplication::applicationStateChanged, &presence,
        [&](Qt::ApplicationState state) { presence.setActive(state == Qt::ApplicationActive); });
    kodosi::TerminalSurfaceController surfaces(terminalSessions, runtime, sessions);
    kodosi::DesktopTray tray(desktopSettings);
    kodosi::installTerminalAccessibility();

    QObject::connect(&runtime, &kodosi::RuntimeBridge::runningChanged, &app, [&](bool running) {
        if (!running) {
            presence.disconnected();
            notes.reset();
        }
    });
    // The workspace has let the account go by now, so nothing shows what these hold of it.
    QObject::connect(&runtime, &kodosi::CommandSink::accountChanged, &app, [&] {
        canvas.reset();
        canvasFiles.reset();
        chats.reset();
        documents.closeAll();
        history.reset();
        providerFiles.reset();
        launcher.reset();
    });
    QObject::connect(&workspace, &kodosi::Workspace::hostReady, &app, [&](int awaySeconds) {
        presence.connected(awaySeconds);
        documents.renewPipes();
        chats.reopenWatched();
        emit notes.lost();
        launcher.refresh(true);
        launcher.resumeWatching();
    });
    QObject::connect(&files, &kodosi::DesktopFileIntegration::filesPicked, &workspace, &kodosi::Workspace::addFiles);
    QObject::connect(&files, &kodosi::DesktopFileIntegration::dosiFilesPicked, &workspace.dosi(), &kodosi::DosiModel::addPicked);
    QObject::connect(&files, &kodosi::DesktopFileIntegration::noteFilesPicked, &notes, &kodosi::Notes::read);
    QObject::connect(&canvasFiles, &kodosi::CanvasFiles::copyReady, &files, &kodosi::DesktopFileIntegration::saveCopy);
    QObject::connect(&chats, &kodosi::SessionChats::copyReady, &files, &kodosi::DesktopFileIntegration::saveCopy);
    // Qt collects garbage in slices. An item that it creates between two slices can lose its properties, and stays empty.
    // Only a new engine reads this, and the programs that the app starts must not get it.
    const bool collectsWhole = !qEnvironmentVariableIsSet("QV4_GC_TIMELIMIT") && qputenv("QV4_GC_TIMELIMIT", "0");
    QQmlApplicationEngine engine;
    if (collectsWhole)
        qunsetenv("QV4_GC_TIMELIMIT");
    [&engine](auto&... models) { (kodosi::qml::provide(engine, models), ...); }(workspace, workspace.account(),
        workspace.people(), workspace.devices(), workspace.projects(), workspace.dosi(), workspace.sessionActions(),
        workspace.sharing(), history, providerFiles, launcher, appearance, desktopSettings, desktop, sessions, tiling, files,
        lifecycle, surfaces, tray, canvas, canvasFiles, documents, notes, canvasWeb, shortcuts, chats, prose, browserSettings,
        screenSharing);
    auto* chatImages = new kodosi::ChatImages(chats);
    engine.addImageProvider(QStringLiteral("canvas"), new kodosi::CanvasImages(canvasFiles));
    engine.addImageProvider(QStringLiteral("chat"), chatImages);
    QObject::connect(&runtime, &kodosi::CommandSink::accountChanged, &engine, [chatImages] { chatImages->clear(); });
    QObject::connect(
        &engine, &QQmlApplicationEngine::objectCreationFailed, &app,
        [] { QCoreApplication::exit(EXIT_FAILURE); }, Qt::QueuedConnection);
    lifecycle.beginInitialStart();
    engine.loadFromModule(QStringLiteral("Kodosi"), QStringLiteral("Main"));
    if (engine.rootObjects().isEmpty())
        return EXIT_FAILURE;
    auto* window = qobject_cast<QWindow*>(engine.rootObjects().first());
    auto* notesWindow = window ? window->findChild<QWindow*>(QStringLiteral("window.notes")) : nullptr;
    if (!notesWindow)
        return EXIT_FAILURE;
#ifdef Q_OS_WIN
    const auto frame = [](QWindow* framed) {
        auto* frame = new kodosi::WindowFrame(*framed);
        if (auto* quick = qobject_cast<QQuickWindow*>(framed)) {
            frame->setColor(quick->color());
            QObject::connect(quick, &QQuickWindow::colorChanged, frame, &kodosi::WindowFrame::setColor);
        }
        return frame;
    };
    frame(window);
    auto* notesFrame = frame(notesWindow);
    notesFrame->setOnTop(desktop.notesOnTop());
    QObject::connect(&desktop, &kodosi::DesktopStateModel::notesOnTopChanged, notesFrame,
        [notesFrame, &desktop] { notesFrame->setOnTop(desktop.notesOnTop()); });
#endif
    files.setTransientParent(window);
    desktop.attachWindow(window, windowSize);
    desktop.attachNotesWindow(notesWindow);
    files.setNotesWindow(notesWindow);
    if (quietly)
        window->showMinimized();
    const auto open = [&](const kodosi::AppActivation& activation) {
        const auto destination = activation.route ? activation.route->destination : std::nullopt;
        if (destination && destination->notification) {
            workspace.sessionActions().openNotified(destination->sessionId, activation.token);
            return;
        }
        desktop.bringToFront(activation.token);
        if (!activation.appVersion.isEmpty())
            lifecycle.offerRestart(activation.appVersion, QStringLiteral(KODOSI_VERSION));
        if (!activation.route)
            return;
        if (destination)
            workspace.sessionActions().route(*destination);
        else
            runtime.report(kodosi::DeepLinkRouter::userMessage(activation.route->error));
    };
    QObject::connect(&sessionNotifications, &kodosi::SessionNotifications::sessionRequested, &workspace.sessionActions(),
        &kodosi::SessionActionsModel::openNotified);
    QObject::connect(&tray, &kodosi::DesktopTray::openRequested, &app, [&] { desktop.bringToFront(); });
#ifdef Q_OS_LINUX
    kodosi::PackageUpdate update(executable);
    lifecycle.setUpdateCheck([executable] { return kodosi::PackageUpdate::ready(executable); });
    QObject::connect(&update, &kodosi::PackageUpdate::availabilityChanged, &lifecycle,
        &kodosi::ApplicationLifecycleModel::setUpdateInstalled);
#elif defined(Q_OS_WIN)
    kodosi::PackageUpdate update;
    QObject::connect(&update, &kodosi::PackageUpdate::staged, &lifecycle,
        [&lifecycle] { lifecycle.setUpdateInstalled(true); });
#endif
    if (!quietly)
        open(launch);
    activations.setHandler(open);
    QObject::connect(&app, &QCoreApplication::aboutToQuit, &lifecycle, [&] { lifecycle.stop(); });
    const auto code = app.exec();
    if (lifecycle.restartRequested()) {
        claim.release();
        if (lifecycle.restartsQuietly())
            settings()->setValue(QStringLiteral("app/reopensQuietly"), QDateTime::currentSecsSinceEpoch());
#ifdef Q_OS_WIN
        if (kodosi::PackageUpdate::openAgainAfterExit())
            return code;
#endif
        QProcess::startDetached(executable, {});
    }
    return code;
}
