#include "app/AppActivation.hpp"
#include "app/AppLanguage.hpp"
#include "app/ApplicationLifecycleModel.hpp"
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
#include <QScopeGuard>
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

using namespace Qt::StringLiterals;
using namespace kodosi;

namespace {

/// Does it now and after every change.
template <typename Sender, typename Signal, typename Apply>
void follow(const Sender& sender, Signal changed, const QObject& context, Apply apply)
{
    apply();
    QObject::connect(&sender, changed, &context, apply);
}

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
    CanvasWeb::registerScheme();
    QApplication app(argc, argv);
    for (const auto* style : { "Regular", "Bold", "Italic", "BoldItalic" })
        loadFont(u":/kodosi/fonts/KodosiNFMono-%1.ttf"_s.arg(QLatin1StringView(style)));
#ifdef Q_OS_WIN
    QFont::insertSubstitutions(
        u"monospace"_s,
        {u"Cascadia Mono"_s, u"Consolas"_s});
#endif
    app.setQuitOnLastWindowClosed(false);
    QCoreApplication::setOrganizationName(u"Kodosi"_s);
    QCoreApplication::setOrganizationDomain(u"kodosi.com"_s);
    QCoreApplication::setApplicationName(u"Kodosi"_s);
    QCoreApplication::setApplicationVersion(QStringLiteral(KODOSI_VERSION));
    AppLanguage::install(
        app, AppLanguage::resolved(QSettings().value(u"app/language"_s).toString()));
    kodosi_set_language(AppLanguage::current().toUtf8().constData());
    const auto executable = QCoreApplication::applicationFilePath();
#ifdef Q_OS_LINUX
    QGuiApplication::setDesktopFileName(u"com.kodosi.Kodosi"_s);
#endif
    std::optional<QSize> windowSize;
    AppActivation launch { .sessionId = {}, .token = takeActivationToken(), .appVersion = {} };
    const auto arguments = app.arguments();
    for (int i = 1; i < arguments.size(); ++i) {
        if (arguments[i] == "--window-size"_L1) {
            if (i + 1 >= arguments.size())
                return EXIT_FAILURE;
            const auto match
                = QRegularExpression(u"^([0-9]+)x([0-9]+)$"_s).match(arguments[++i]);
            if (!match.hasMatch() || match.captured(1).toInt() < 820 || match.captured(2).toInt() < 560)
                return EXIT_FAILURE;
            windowSize = QSize(match.captured(1).toInt(), match.captured(2).toInt());
        } else if (!arguments[i].startsWith(u'-')) {
            launch.sessionId = notifiedSession(arguments[i]).value_or(QString {});
        }
    }

    AppActivations activations;
    auto claim = qScopeGuard([] { kodosi_close_app(); });
    const char* preferences = nullptr;
    auto role = kodosi_prepare(&AppActivations::receive, &activations, &preferences);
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
    const QtLogForwarder logs;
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
        const auto restarted = store->value(u"app/reopensQuietly"_s).toLongLong();
        store->remove(u"app/reopensQuietly"_s);
        return restarted > 0 && qAbs(QDateTime::currentSecsSinceEpoch() - restarted) < 120;
    }();
    AppLanguage::install(
        app, AppLanguage::resolved(settings()->value(u"app/language"_s).toString()));
    kodosi_set_language(AppLanguage::current().toUtf8().constData());
    TerminalSessionRegistry terminalSessions;
    RuntimeBridge runtime(terminalSessions);
    ApplicationLifecycleModel lifecycle(runtime);
    SessionCatalogModel sessions(runtime);
    CanvasModel canvas(runtime, sessions);
    CanvasFiles canvasFiles(runtime, sessions);
    DesktopStateModel desktop(settings(), sessions, canvas);
    DesktopSettings desktopSettings(settings(), QSystemTrayIcon::isSystemTrayAvailable());
    Workspace workspace(runtime, sessions, canvas, desktop, desktopSettings);
    BrowserSettingsModel browserSettings(runtime);
    ScreenSharingModel screenSharing(runtime);
    CanvasDocuments documents(runtime, runtime, sessions);
    Notes notes(runtime);
    SessionChats chats(runtime, documents, sessions);
    ChatProse prose;
    CanvasWeb canvasWeb(canvasFiles);
    ConversationHistoryModel history(runtime);
    ProviderFilesModel providerFiles(runtime);
    AgentLauncherModel launcher(runtime);
    AppearanceModel appearance(settings());
    QStringList families;
    for (const auto& weight : { u"Regular"_s, u"Medium"_s, u"SemiBold"_s, u"Bold"_s, u"Heavy"_s })
        families.append(loadFont(u":/kodosi/fonts/KodosiNF-%1.otf"_s.arg(weight)));
    appearance.setInitialsFamily(families.last());
    const auto systemFont = QGuiApplication::font();
    appearance.setFontFamilies(systemFont.family(), families.first());
    follow(appearance, &AppearanceModel::appFontChanged, app, [&] {
        auto font = systemFont;
        font.setFamily(appearance.fontFamily());
        QGuiApplication::setFont(font);
    });
    follow(appearance, &AppearanceModel::terminalLookChanged, workspace, [&] { workspace.setTerminalLook(appearance.terminalLook()); });
    ShortcutsModel shortcuts(settings());
    follow(shortcuts, &ShortcutsModel::keysChanged, app, [&] { TerminalView::setAppKeys(shortcuts.taken()); });
    DesktopFileIntegration files;
    SessionTilingLayoutModel tiling;
    follow(desktop, &DesktopStateModel::stageChanged, tiling,
        [&] { tiling.setStage(desktop.stagedSessionIds(), desktop.selectedSessionId(), desktop.stageLayoutMode()); });
    workspace.sessionActions().setStartSize([&] {
        const auto* window = QGuiApplication::focusWindow();
        return TerminalView::startSize(tiling.nextTerminalSize(), desktopSettings.fontFamily(),
            desktopSettings.fontSize(), desktopSettings.lineHeight(),
            window != nullptr ? window->devicePixelRatio() : qApp->devicePixelRatio());
    });
    SystemNotificationDriver notifications;
    SessionNotifications sessionNotifications(runtime, sessions, notifications);
    follow(desktopSettings, &DesktopSettings::settingsChanged, sessionNotifications, [&] {
        sessionNotifications.setNotifies(desktopSettings.notifies());
        lifecycle.setUpdatesAutomatically(desktopSettings.updatesAutomatically());
    });
    SystemPresenceSource presenceSource;
    PresenceReporter presence(runtime, presenceSource);
    lifecycle.setQuietRestartCheck([&presence] { return presence.quietForRestart(); });
    presence.setActive(QGuiApplication::applicationState() == Qt::ApplicationActive);
    QObject::connect(&app, &QGuiApplication::applicationStateChanged, &presence,
        [&](Qt::ApplicationState state) { presence.setActive(state == Qt::ApplicationActive); });
    TerminalSurfaceController surfaces(terminalSessions, runtime, sessions);
    DesktopTray tray(desktopSettings);
    installTerminalAccessibility();

    QObject::connect(&runtime, &RuntimeBridge::runningChanged, &app, [&](bool running) {
        if (!running) {
            presence.disconnected();
            notes.reset();
        }
    });
    // The workspace has let the account go by now, so nothing shows what these hold of it.
    QObject::connect(&runtime, &CommandSink::accountChanged, &app, [&] {
        canvas.reset();
        canvasFiles.reset();
        chats.reset();
        documents.closeAll();
        history.reset();
        providerFiles.reset();
        launcher.reset();
    });
    QObject::connect(&workspace, &Workspace::hostReady, &app, [&](int awaySeconds) {
        presence.connected(awaySeconds);
        documents.renewPipes();
        chats.reopenWatched();
        emit notes.lost();
        launcher.refresh(true);
        launcher.resumeWatching();
    });
    QObject::connect(&files, &DesktopFileIntegration::failed, &runtime, qOverload<const QString&>(&CommandSink::report));
    QObject::connect(&files, &DesktopFileIntegration::filesPicked, &workspace, &Workspace::addFiles);
    QObject::connect(&files, &DesktopFileIntegration::dosiFilesPicked, &workspace.dosi(), &DosiModel::addPicked);
    QObject::connect(&files, &DesktopFileIntegration::noteFilesPicked, &notes, &Notes::read);
    QObject::connect(&canvasFiles, &CanvasFiles::copyReady, &files, &DesktopFileIntegration::saveCopy);
    QObject::connect(&chats, &SessionChats::copyReady, &files, &DesktopFileIntegration::saveCopy);
    // Qt collects garbage in slices. An item that it creates between two slices can lose its properties, and stays empty.
    // Only a new engine reads this, and the programs that the app starts must not get it.
    const bool collectsWhole = !qEnvironmentVariableIsSet("QV4_GC_TIMELIMIT") && qputenv("QV4_GC_TIMELIMIT", "0");
    QQmlApplicationEngine engine;
    if (collectsWhole)
        qunsetenv("QV4_GC_TIMELIMIT");
    [&engine](auto&... models) { (qml::provide(engine, models), ...); }(workspace, workspace.account(),
        workspace.people(), workspace.devices(), workspace.projects(), workspace.dosi(), workspace.sessionActions(),
        workspace.sharing(), history, providerFiles, launcher, appearance, desktopSettings, desktop, sessions, tiling, files,
        lifecycle, surfaces, tray, canvas, canvasFiles, documents, notes, canvasWeb, shortcuts, chats, prose, browserSettings,
        screenSharing);
    auto* chatImages = new ChatImages(chats);
    engine.addImageProvider(u"canvas"_s, new CanvasImages(canvasFiles));
    engine.addImageProvider(u"chat"_s, chatImages);
    QObject::connect(&runtime, &CommandSink::accountChanged, &engine, [chatImages] { chatImages->clear(); });
    QObject::connect(
        &engine, &QQmlApplicationEngine::objectCreationFailed, &app,
        [] { QCoreApplication::exit(EXIT_FAILURE); }, Qt::QueuedConnection);
    lifecycle.start();
    engine.loadFromModule(u"Kodosi"_s, u"Main"_s);
    if (engine.rootObjects().isEmpty())
        return EXIT_FAILURE;
    auto* window = qobject_cast<QWindow*>(engine.rootObjects().first());
    auto* notesWindow = window ? window->findChild<QWindow*>(u"window.notes"_s) : nullptr;
    if (!notesWindow)
        return EXIT_FAILURE;
#ifdef Q_OS_WIN
    const auto frame = [](QWindow* framed) {
        auto* frame = new WindowFrame(*framed);
        if (auto* quick = qobject_cast<QQuickWindow*>(framed)) {
            frame->setColor(quick->color());
            QObject::connect(quick, &QQuickWindow::colorChanged, frame, &WindowFrame::setColor);
        }
        return frame;
    };
    frame(window);
    auto* notesFrame = frame(notesWindow);
    follow(desktop, &DesktopStateModel::notesOnTopChanged, *notesFrame, [&, notesFrame] { notesFrame->setOnTop(desktop.notesOnTop()); });
#endif
    files.setTransientParent(window);
    desktop.attachWindow(window, windowSize);
    desktop.attachNotesWindow(notesWindow);
    files.setNotesWindow(notesWindow);
    if (quietly)
        window->showMinimized();
    const auto open = [&](const AppActivation& activation) {
        if (!activation.sessionId.isEmpty())
            return workspace.sessionActions().openNotified(activation.sessionId, activation.token);
        desktop.bringToFront(activation.token);
        if (!activation.appVersion.isEmpty())
            lifecycle.offerRestart(activation.appVersion, QStringLiteral(KODOSI_VERSION));
    };
    QObject::connect(&sessionNotifications, &SessionNotifications::sessionRequested, &workspace.sessionActions(),
        &SessionActionsModel::openNotified);
    QObject::connect(&tray, &DesktopTray::openRequested, &app, [&] { desktop.bringToFront(); });
#ifdef Q_OS_LINUX
    PackageUpdate update(executable);
    lifecycle.setUpdateCheck([executable] { return PackageUpdate::ready(executable); });
    QObject::connect(&update, &PackageUpdate::availabilityChanged, &lifecycle,
        &ApplicationLifecycleModel::setUpdateInstalled);
#elif defined(Q_OS_WIN)
    PackageUpdate update;
    QObject::connect(&update, &PackageUpdate::staged, &lifecycle,
        [&lifecycle] { lifecycle.setUpdateInstalled(true); });
#endif
    if (!quietly)
        open(launch);
    activations.setHandler(open);
    QObject::connect(&app, &QCoreApplication::aboutToQuit, &lifecycle, [&] { lifecycle.stop(); });
    const auto code = app.exec();
    if (lifecycle.restartRequested()) {
        claim.dismiss();
        kodosi_close_app();
        if (lifecycle.restartsQuietly())
            settings()->setValue(u"app/reopensQuietly"_s, QDateTime::currentSecsSinceEpoch());
#ifdef Q_OS_WIN
        if (PackageUpdate::openAgainAfterExit())
            return code;
#endif
        QProcess::startDetached(executable, {});
    }
    return code;
}
