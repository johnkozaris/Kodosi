#pragma once
#include "presentation/WindowPlace.hpp"
#include <QObject>
#include <QPointer>
#include <QSettings>
#include <QHash>
#include <QJsonArray>
#include <QJsonObject>
#include <QSize>
#include <QStringList>
#include <QVariantMap>
#include <memory>
#include <optional>

class QWindow;
namespace kodosi {
class CanvasModel;
class SessionCatalogModel;
class DesktopStateModel final : public QObject {
    Q_OBJECT
    Q_PROPERTY(ActiveView activeView READ activeView WRITE setActiveView NOTIFY activeViewChanged FINAL)
    Q_PROPERTY(SettingsSection settingsSection READ settingsSection WRITE setSettingsSection NOTIFY settingsSectionChanged FINAL)
    Q_PROPERTY(bool focusesDeviceCode READ focusesDeviceCode WRITE setFocusesDeviceCode NOTIFY focusesDeviceCodeChanged FINAL)
    Q_PROPERTY(bool sidebarOpen READ sidebarOpen WRITE setSidebarOpen NOTIFY sidebarOpenChanged FINAL)
    Q_PROPERTY(bool projectsCollapsed READ projectsCollapsed WRITE setProjectsCollapsed NOTIFY projectsCollapsedChanged FINAL)
    Q_PROPERTY(bool groupUnreads READ groupUnreads WRITE setGroupUnreads NOTIFY groupUnreadsChanged FINAL)
    Q_PROPERTY(QStringList unreadSection READ unreadSection NOTIFY unreadSectionChanged FINAL)
    Q_PROPERTY(bool dosiOpen READ dosiOpen WRITE setDosiOpen NOTIFY dosiOpenChanged FINAL)
    Q_PROPERTY(bool dosiCanvasShown READ dosiCanvasShown WRITE setDosiCanvasShown NOTIFY dosiCanvasChanged FINAL)
    Q_PROPERTY(QString dosiCanvasComputer READ dosiCanvasComputer WRITE setDosiCanvasComputer NOTIFY dosiCanvasChanged FINAL)
    Q_PROPERTY(bool dosiTakesKeys READ dosiTakesKeys WRITE setDosiTakesKeys NOTIFY dosiTakesKeysChanged FINAL)
    Q_PROPERTY(bool dosiOn READ dosiOn NOTIFY dosiOnChanged FINAL)
    Q_PROPERTY(qreal sidebarWidth READ sidebarWidth NOTIFY sidebarWidthChanged FINAL)
    Q_PROPERTY(QString selectedSessionId READ selectedSessionId NOTIFY selectedSessionIdChanged FINAL)
    Q_PROPERTY(QStringList stagedSessionIds READ stagedSessionIds NOTIFY stagedSessionIdsChanged FINAL)
    Q_PROPERTY(QStringList pinnedSessionIds READ pinnedSessionIds NOTIFY pinnedSessionIdsChanged FINAL)
    Q_PROPERTY(QStringList folderOrder READ folderOrder NOTIFY folderOrderChanged FINAL)
    Q_PROPERTY(QString canvasSessionId READ canvasSessionId NOTIFY canvasChanged FINAL)
    Q_PROPERTY(bool canvasWide READ canvasWide WRITE setCanvasWide NOTIFY canvasChanged FINAL)
    Q_PROPERTY(qreal canvasWidth READ canvasWidth WRITE setCanvasWidth NOTIFY canvasChanged FINAL)
    Q_PROPERTY(StageLayoutMode stageLayoutMode READ stageLayoutMode NOTIFY stageLayoutModeChanged FINAL)
    Q_PROPERTY(QString lastError READ lastError NOTIFY lastErrorChanged FINAL)
    Q_PROPERTY(bool modalOpen READ modalOpen NOTIFY modalOpenChanged FINAL)
    Q_PROPERTY(QStringList notedOutside READ notedOutside NOTIFY notedOutsideChanged FINAL)
    Q_PROPERTY(QVariantMap dismissedNotes READ dismissedNotes NOTIFY dismissedNotesChanged FINAL)
    Q_PROPERTY(QString launcherPrompt READ launcherPrompt NOTIFY launcherDraftChanged FINAL)
    Q_PROPERTY(QString launcherCommand READ launcherCommand NOTIFY launcherDraftChanged FINAL)
    Q_PROPERTY(QVariant launcherTarget READ launcherTarget NOTIFY launcherDraftChanged FINAL)
    Q_PROPERTY(QVariantMap launcherFolders READ launcherFolders NOTIFY launcherDraftChanged FINAL)
    Q_PROPERTY(bool notesOnTop READ notesOnTop WRITE setNotesOnTop NOTIFY notesOnTopChanged FINAL)
public:
    enum ActiveView { Sessions, Projects, People, Settings };
    Q_ENUM(ActiveView)
    /// The sections of Settings, in the order both desktop apps show them.
    enum SettingsSection { General, Terminal, Agents, Dosi, Browser, Documents, Account, Shortcuts };
    Q_ENUM(SettingsSection)
    enum StageLayoutMode { Grid, Focus };
    Q_ENUM(StageLayoutMode)
    explicit DesktopStateModel(std::unique_ptr<QSettings> settings, QObject* parent = nullptr);
    ~DesktopStateModel() override;
    ActiveView activeView() const { return m_activeView; }
    SettingsSection settingsSection() const { return m_settingsSection; }
    bool focusesDeviceCode() const { return m_focusesDeviceCode; }
    bool sidebarOpen() const { return m_sidebarOpen; }
    bool projectsCollapsed() const { return m_projectsCollapsed; }
    bool groupUnreads() const { return m_groupUnreads; }
    QStringList unreadSection() const { return m_unreadSection; }
    bool dosiOpen() const { return m_dosiOpen; }
    bool dosiCanvasShown() const { return m_dosiCanvasShown; }
    QString dosiCanvasComputer() const { return m_dosiCanvasComputer; }
    bool dosiTakesKeys() const { return m_dosiTakesKeys; }
    bool dosiOn() const { return m_dosiOn; }
    qreal sidebarWidth() const;
    QString selectedSessionId() const { return m_selected; }
    QStringList stagedSessionIds() const { return m_staged; }
    QStringList pinnedSessionIds() const { return m_pins; }
    QStringList folderOrder() const { return m_folderOrder; }
    Q_INVOKABLE void togglePin(const QString& id);
    Q_INVOKABLE void arrangePins(const QStringList& ids);
    Q_INVOKABLE void arrangeFolders(const QStringList& keys);
    Q_INVOKABLE bool moveStaged(const QString& id, const QString& target);
    QString canvasSessionId() const { return m_canvas; }
    bool canvasWide() const { return m_canvasWide; }
    qreal canvasWidth() const { return m_canvasWidth; }
    void setCanvasWide(bool value);
    void setCanvasWidth(qreal value);
    Q_INVOKABLE void openCanvas(const QString& id, const QString& section = {});
    void hideCanvas();
    Q_INVOKABLE void closeCanvas();
    StageLayoutMode stageLayoutMode() const { return m_mode; }
    QString lastError() const { return m_error; }
    void setActiveView(ActiveView value);
    /// Opens Settings or Friends, or leaves it when it is already in front: the key that opened a page closes it.
    Q_INVOKABLE void togglePage(ActiveView page);
    /// Settings and Friends give the window back to the sessions or the project that had it.
    Q_INVOKABLE void leavePage();
    void setSettingsSection(SettingsSection value);
    void setFocusesDeviceCode(bool value);
    /// Opens Settings at a section. To approve a device, the Account section puts the keyboard in its code field.
    Q_INVOKABLE void showSettings(SettingsSection section, bool focusesDeviceCode = false);
    void setSidebarOpen(bool value);
    void setProjectsCollapsed(bool value);
    void setGroupUnreads(bool value);
    void setDosiOpen(bool value);
    void setDosiCanvasShown(bool value);
    void setDosiCanvasComputer(const QString& value);
    void setDosiTakesKeys(bool value);
    void setDosiOn(bool value);
    Q_INVOKABLE void openDosi();
    Q_INVOKABLE void toggleDosi();
    Q_INVOKABLE void resizeSidebar(qreal width);
    void attachSessionCatalog(SessionCatalogModel* sessions);
    void attachCanvas(CanvasModel* canvas);
    [[nodiscard]] QWindow* window() const;
    void attachWindow(QWindow* window, std::optional<QSize> sizeOverride = std::nullopt);
    void attachNotesWindow(QWindow* window);
    bool notesOnTop() const { return m_notesOnTop; }
    void setNotesOnTop(bool value);
    Q_INVOKABLE void bringToFront(const QString& activationToken = {});
    void askForAttention();
    void answerShowRequest();
    Q_INVOKABLE bool selectSession(const QString& id);
    Q_INVOKABLE void selectAdjacentSession(int offset);
    bool stageSession(const QString& id, bool revealStage = true);
    bool unstageSession(const QString& id);
    bool hasRoom(const QString& id) const;
    bool roomFor(const QString& id);
    Q_INVOKABLE void toggleFocusForSelectedSession();
    Q_INVOKABLE void setStageLayoutMode(StageLayoutMode mode);
    void keepShown();
    bool modalOpen() const { return !m_modals.isEmpty(); }
    bool watching() const;
    bool onScreen() const;
    Q_INVOKABLE void setModalVisible(QObject* modal, bool visible);
    void dismissDialogs();
    Q_INVOKABLE void clearError();
    QStringList notedOutside() const { return m_notedOutside; }
    Q_INVOKABLE void noteOutside(const QString& id);
    QVariantMap dismissedNotes() const { return m_dismissedNotes; }
    Q_INVOKABLE void dismissNote(const QString& id, const QString& note);
    void switchAccount(const QString& userId);
    void noteClosing(const QString& id);
    void cancelClosing(const QString& id);
    QString launcherPrompt() const { return m_launcher.prompt; }
    QString launcherCommand() const { return m_launcher.command; }
    QVariant launcherTarget() const { return m_launcher.target; }
    QVariantMap launcherFolders() const { return m_launcher.folders; }
    Q_INVOKABLE void selectLauncherComputer(const QString& computer);
    Q_INVOKABLE void setLauncherFolder(const QString& computer, const QString& path);
    Q_INVOKABLE void editLauncher(bool command, const QString& text, const QString& computer, const QString& directory);
    enum class LaunchInput { Command, Prompt, Install };
    void submittedLaunch(const QString& request, LaunchInput input);
    void finishLaunch(const QString& request);
    void clearLauncherDraft();
signals:
    void watchingChanged();
    void onScreenChanged();
    void activeViewChanged();
    void settingsSectionChanged();
    void focusesDeviceCodeChanged();
    void sidebarOpenChanged();
    void projectsCollapsedChanged();
    void groupUnreadsChanged();
    void unreadSectionChanged();
    void dosiOpenChanged();
    void dosiCanvasChanged();
    void dosiTakesKeysChanged();
    void dosiOnChanged();
    void sidebarWidthChanged();
    void stageChanged();
    void selectedSessionIdChanged();
    void stagedSessionIdsChanged();
    void pinnedSessionIdsChanged();
    void folderOrderChanged();
    void canvasChanged();
    void stageLayoutModeChanged();
    void lastErrorChanged();
    void modalOpenChanged();
    void dialogsDismissed();
    void notedOutsideChanged();
    void dismissedNotesChanged();
    void launcherDraftChanged();
    void launchAccepted(QString request);
    void restored(const QStringList& sessionIds);
    void madeRoom(const QString& sessionId);
    /// Find in chat was asked for a session. The tile that shows it opens its find field.
    void findRequested(const QString& sessionId);
    void dosiFindRequested();
    /// The person asked to sign in, or to go on with it. The window shows the sign-in sheet.
    void signInRequested();
    /// The person asked to quit. The window asks first when sessions would stop.
    void quitRequested();
    void notesOnTopChanged();

protected:
    bool eventFilter(QObject*, QEvent*) override;

private:
    std::unique_ptr<QSettings> m_settings;
    WindowPlace m_place;
    WindowPlace m_notesPlace;
    QPointer<SessionCatalogModel> m_sessions;
    QPointer<CanvasModel> m_canvasModel;
    QPointer<QWindow> m_window;
    QPointer<QWindow> m_notesWindow;
    bool m_notesOnTop = false;
    QHash<QObject*, QMetaObject::Connection> m_modals;
    QJsonObject m_stage;
    QJsonObject m_saved;
    QString m_account;
    bool m_kept = false;
    QString m_selected;
    QStringList m_staged;
    QStringList m_pins;
    QStringList m_folderOrder;
    QString m_canvas;
    bool m_canvasWide = false;
    qreal m_canvasWidth = 0;
    QStringList m_notedOutside;
    QVariantMap m_dismissedNotes;
    QString m_error;
    struct LauncherDraft {
        // An unset target follows the preference. An empty computer explicitly means this computer.
        QVariant target;
        QVariantMap folders;
        QString prompt;
        QString command;
        QString request;
        LaunchInput submitted = LaunchInput::Command;
    } m_launcher;
    ActiveView m_activeView = Sessions;
    ActiveView m_workView = Sessions;
    SettingsSection m_settingsSection = General;
    bool m_focusesDeviceCode = false;
    bool m_sidebarOpen = true;
    bool m_projectsCollapsed = false;
    bool m_groupUnreads = false;
    QStringList m_unreadSection;
    bool m_dosiOpen = false;
    bool m_dosiCanvasShown = false;
    QString m_dosiCanvasComputer;
    bool m_dosiTakesKeys = false;
    bool m_dosiOn = true;
    qreal m_listWidth = 252;
    qreal m_dosiWidth = 420;
    StageLayoutMode m_mode = Focus;
    bool showsSomething(const QString& id) const;
    QJsonObject showing(const QString& id) const;
    QJsonObject origin(const QString& id) const;
    QJsonArray step(const QJsonObject& action);
    void show(const QJsonObject& next);
    void save(const QJsonObject& saved);
    void reconcile();
    void updateUnreads();
    void reportFullStage();
};
}
