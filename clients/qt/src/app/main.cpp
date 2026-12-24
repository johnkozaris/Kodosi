#include "app/AppDependencies.hpp"
#include "app/AppLanguage.hpp"
#include "canvas/CanvasWeb.hpp"
#include "logging/QtLogForwarder.hpp"
#include "presentation/settings/AppearanceModel.hpp"
#include "terminal/TerminalAccessibility.hpp"
#include <kodosi_runtime.h>
#include <QApplication>
#include <QDateTime>
#include <QProcess>
#include <QRegularExpression>
#include <QScopeGuard>
#include <QSettings>
#include <QSystemTrayIcon>
#include <memory>
#include <optional>
#ifdef Q_OS_WIN
#include <QFont>
#endif

using namespace Qt::StringLiterals;
using namespace kodosi;

namespace {

/// What Qt reads before there is an app.
void prepareQt()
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
}

/// The fonts, the name and the language of the app.
void introduce(QApplication& app)
{
    for (const auto* style : { "Regular", "Bold", "Italic", "BoldItalic" })
        AppearanceModel::loadFont(u":/kodosi/fonts/KodosiNFMono-%1.ttf"_s.arg(QLatin1StringView(style)));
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
#ifdef Q_OS_LINUX
    QGuiApplication::setDesktopFileName(u"com.kodosi.Kodosi"_s);
#endif
    AppLanguage::install(app, QSettings().value(u"app/language"_s).toString());
}

/// What the app was started with.
struct Start {
    AppActivation activation;
    std::optional<QSize> windowSize;
};

/// Nothing when the arguments make no sense.
std::optional<Start> readArguments(const QStringList& arguments)
{
    Start start { .activation = { .sessionId = {}, .token = takeActivationToken(), .appVersion = {} }, .windowSize = {} };
    for (int i = 1; i < arguments.size(); ++i) {
        if (arguments[i] == "--window-size"_L1) {
            if (i + 1 >= arguments.size())
                return {};
            const auto match
                = QRegularExpression(u"^([0-9]+)x([0-9]+)$"_s).match(arguments[++i]);
            if (!match.hasMatch() || match.captured(1).toInt() < 820 || match.captured(2).toInt() < 560)
                return {};
            start.windowSize = QSize(match.captured(1).toInt(), match.captured(2).toInt());
        } else if (!arguments[i].startsWith(u'-')) {
            start.activation.sessionId = linkedSession(arguments[i]).value_or(QString {});
        }
    }
    return start;
}

QString startFailure()
{
    kodosi_start_failure_t failure {};
    return kodosi_last_start_failure(&failure) == 1 ? QString::fromUtf8(failure.message)
                                                    : QCoreApplication::translate("main", "Kodosi could not start.");
}

/// The preferences of the person, or those of a copy of the app that has a place of its own.
std::unique_ptr<QSettings> openPreferences(const QString& path)
{
    if (path.isEmpty())
        return std::make_unique<QSettings>();
    auto isolated = std::make_unique<QSettings>(path, QSettings::IniFormat);
    isolated->setFallbacksEnabled(false);
    return isolated;
}

/// An update restarts the app by itself while nobody looks at it. The next start then stays out of the way.
void reopenQuietly(QSettings& preferences)
{
    preferences.setValue(u"app/reopensQuietly"_s, QDateTime::currentSecsSinceEpoch());
}

bool reopenedQuietly(QSettings& preferences)
{
    const auto restarted = preferences.value(u"app/reopensQuietly"_s).toLongLong();
    preferences.remove(u"app/reopensQuietly"_s);
    return restarted > 0 && qAbs(QDateTime::currentSecsSinceEpoch() - restarted) < 120;
}

}

int main(int argc, char* argv[])
{
    prepareQt();
    QApplication app(argc, argv);
    introduce(app);
    const auto executable = QCoreApplication::applicationFilePath();
    const auto start = readArguments(app.arguments());
    if (!start)
        return EXIT_FAILURE;

    AppActivations activations;
    auto claim = qScopeGuard([] { kodosi_close_app(); });
    const char* preferencesPath = nullptr;
    auto role = kodosi_prepare(&AppActivations::receive, &activations, &preferencesPath);
    if (role == KODOSI_APP_SECONDARY) {
        const auto json = start->activation.toJson();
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
    const auto preferences = [path = QString::fromUtf8(preferencesPath)] { return openPreferences(path); };
    const bool quietly = reopenedQuietly(*preferences());
    DesktopSettings settings(preferences(), QSystemTrayIcon::isSystemTrayAvailable());
    AppLanguage::install(app, settings.language());
    installTerminalAccessibility();
    AppDependencies parts(preferences, settings, executable);
    if (!parts.open(start->windowSize, quietly))
        return EXIT_FAILURE;
    if (!quietly)
        parts.activate(start->activation);
    activations.setHandler([&parts](const AppActivation& activation) { parts.activate(activation); });
    QObject::connect(&app, &QCoreApplication::aboutToQuit, &parts, [&parts] { parts.lifecycle().stop(); });

    const auto code = app.exec();
    if (parts.lifecycle().restartRequested()) {
        claim.dismiss();
        kodosi_close_app();
        if (parts.lifecycle().restartsQuietly())
            reopenQuietly(*preferences());
#ifdef Q_OS_WIN
        if (PackageUpdate::openAgainAfterExit())
            return code;
#endif
        QProcess::startDetached(executable, {});
    }
    return code;
}
