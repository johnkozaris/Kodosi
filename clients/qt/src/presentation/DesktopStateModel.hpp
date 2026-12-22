#pragma once

#include "presentation/WindowPlace.hpp"

#include <QHash>
#include <QJsonArray>
#include <QJsonObject>
#include <QObject>
#include <QPointer>
#include <QSettings>
#include <QSize>
#include <QStringList>
#include <QVariantMap>

#include <memory>
#include <optional>

class QWindow;

namespace kodosi {
class CanvasModel;
class SessionCatalogModel;

/// What the window shows: the page, the sidebar, Dosi, and the stage with its sessions. It stays after a restart.
class DesktopStateModel final : public QObject {
    Q_OBJECT
    Q_PROPERTY(ActiveView activeView READ activeView WRITE setActiveView NOTIFY activeViewChanged FINAL)
    Q_PROPERTY(SettingsSection settingsSection MEMBER m_settingsSection NOTIFY settingsSectionChanged FINAL)
    Q_PROPERTY(bool focusesDeviceCode MEMBER m_focusesDeviceCode NOTIFY focusesDeviceCodeChanged FINAL)
    Q_PROPERTY(bool sidebarOpen READ sidebarOpen WRITE setSidebarOpen NOTIFY sidebarOpenChanged FINAL)
    Q_PROPERTY(qreal sidebarWidth READ sidebarWidth NOTIFY sidebarWidthChanged FINAL)
    Q_PROPERTY(bool projectsCollapsed MEMBER m_projectsCollapsed WRITE setProjectsCollapsed NOTIFY projectsCollapsedChanged FINAL)
    Q_PROPERTY(bool groupUnreads MEMBER m_groupUnreads WRITE setGroupUnreads NOTIFY groupUnreadsChanged FINAL)
    Q_PROPERTY(QStringList unreadSection MEMBER m_unreadSection NOTIFY unreadSectionChanged FINAL)
    Q_PROPERTY(bool dosiOpen READ dosiOpen WRITE setDosiOpen NOTIFY dosiOpenChanged FINAL)
    Q_PROPERTY(bool dosiCanvasShown READ dosiCanvasShown WRITE setDosiCanvasShown NOTIFY dosiCanvasChanged FINAL)
    Q_PROPERTY(QString dosiCanvasComputer READ dosiCanvasComputer WRITE setDosiCanvasComputer NOTIFY dosiCanvasChanged FINAL)
    Q_PROPERTY(bool dosiTakesKeys READ dosiTakesKeys MEMBER m_dosiTakesKeys NOTIFY dosiTakesKeysChanged FINAL)
    Q_PROPERTY(bool dosiOn MEMBER m_dosiOn WRITE setDosiOn NOTIFY dosiOnChanged FINAL)
    Q_PROPERTY(QString selectedSessionId READ selectedSessionId NOTIFY selectedSessionIdChanged FINAL)
    Q_PROPERTY(QStringList stagedSessionIds READ stagedSessionIds NOTIFY stagedSessionIdsChanged FINAL)
    Q_PROPERTY(StageLayoutMode stageLayoutMode READ stageLayoutMode NOTIFY stageChanged FINAL)
    Q_PROPERTY(QStringList pinnedSessionIds MEMBER m_pins NOTIFY pinnedSessionIdsChanged FINAL)
    Q_PROPERTY(QString canvasSessionId READ canvasSessionId NOTIFY canvasChanged FINAL)
    Q_PROPERTY(bool canvasWide MEMBER m_canvasWide WRITE setCanvasWide NOTIFY canvasChanged FINAL)
    Q_PROPERTY(qreal canvasWidth MEMBER m_canvasWidth NOTIFY canvasChanged FINAL)
    Q_PROPERTY(QString lastError READ lastError NOTIFY lastErrorChanged FINAL)
    Q_PROPERTY(bool modalOpen READ modalOpen NOTIFY modalOpenChanged FINAL)
    Q_PROPERTY(QStringList notedOutside MEMBER m_notedOutside NOTIFY notedOutsideChanged FINAL)
    Q_PROPERTY(QVariantMap dismissedNotes MEMBER m_dismissedNotes NOTIFY dismissedNotesChanged FINAL)
    Q_PROPERTY(bool notesOnTop READ notesOnTop WRITE setNotesOnTop NOTIFY notesOnTopChanged FINAL)

public:
    enum ActiveView { Sessions, Projects, People, Settings };
    Q_ENUM(ActiveView)
    /// The sections of Settings, in the order both desktop apps show them.
    enum SettingsSection { General, Terminal, Agents, Dosi, Browser, Documents, Account, Shortcuts };
    Q_ENUM(SettingsSection)
    enum StageLayoutMode { Grid, Focus };
    Q_ENUM(StageLayoutMode)

    DesktopStateModel(std::unique_ptr<QSettings> settings, SessionCatalogModel& sessions, CanvasModel& canvas);
    ~DesktopStateModel() override;

    [[nodiscard]] ActiveView activeView() const { return m_activeView; }
    void setActiveView(ActiveView value);
    /// Opens Settings or Friends, or leaves it when it is already in front: the key that opened a page closes it.
    Q_INVOKABLE void togglePage(ActiveView page);
    /// Settings and Friends give the window back to the sessions or the project that had it.
    Q_INVOKABLE void leavePage();
    /// Opens Settings at a section. To approve a device, the Account section puts the keyboard in its code field.
    Q_INVOKABLE void showSettings(SettingsSection section, bool focusesDeviceCode = false);

    [[nodiscard]] bool sidebarOpen() const { return m_sidebarOpen; }
    void setSidebarOpen(bool value);
    [[nodiscard]] qreal sidebarWidth() const;
    Q_INVOKABLE void resizeSidebar(qreal width);
    void setProjectsCollapsed(bool value);
    void setGroupUnreads(bool value);

    [[nodiscard]] bool dosiOpen() const { return m_dosiOpen; }
    void setDosiOpen(bool value);
    [[nodiscard]] bool dosiCanvasShown() const { return m_dosiCanvasShown; }
    void setDosiCanvasShown(bool value);
    [[nodiscard]] QString dosiCanvasComputer() const { return m_dosiCanvasComputer; }
    void setDosiCanvasComputer(const QString& value);
    [[nodiscard]] bool dosiTakesKeys() const { return m_dosiTakesKeys; }
    void setDosiOn(bool value);
    Q_INVOKABLE void openDosi();
    Q_INVOKABLE void toggleDosi();

    [[nodiscard]] QString selectedSessionId() const { return m_selected; }
    [[nodiscard]] QStringList stagedSessionIds() const { return m_staged; }
    [[nodiscard]] StageLayoutMode stageLayoutMode() const { return m_mode; }
    Q_INVOKABLE void setStageLayoutMode(StageLayoutMode mode);
    Q_INVOKABLE bool selectSession(const QString& id);
    Q_INVOKABLE void selectAdjacentSession(int offset);
    Q_INVOKABLE void toggleFocusForSelectedSession();
    Q_INVOKABLE bool moveStaged(const QString& id, const QString& target);
    bool stageSession(const QString& id, bool revealStage = true);
    bool unstageSession(const QString& id);
    [[nodiscard]] bool hasRoom(const QString& id) const;
    bool roomFor(const QString& id);
    void keepShown();
    void noteClosing(const QString& id);
    void cancelClosing(const QString& id);
    Q_INVOKABLE void togglePin(const QString& id);
    Q_INVOKABLE void arrangePins(const QStringList& ids);
    Q_INVOKABLE void arrangeFolders(const QStringList& keys);

    [[nodiscard]] QString canvasSessionId() const { return m_canvas; }
    void setCanvasWide(bool value);
    void openCanvas(const QString& id, const QString& section = {});
    void closeCanvas();

    [[nodiscard]] QString lastError() const { return m_error; }
    Q_INVOKABLE void clearError();
    [[nodiscard]] bool modalOpen() const { return !m_modals.isEmpty(); }
    Q_INVOKABLE void setModalVisible(QObject* modal, bool visible);
    void dismissDialogs();
    Q_INVOKABLE void noteOutside(const QString& id);
    Q_INVOKABLE void dismissNote(const QString& id, const QString& note);
    void switchAccount(const QString& userId);

    [[nodiscard]] QWindow* window() const;
    void attachWindow(QWindow* window, std::optional<QSize> sizeOverride = std::nullopt);
    void attachNotesWindow(QWindow* window);
    [[nodiscard]] bool notesOnTop() const { return m_notesOnTop; }
    void setNotesOnTop(bool value);
    /// The person looks at the window, or could.
    [[nodiscard]] bool watching() const;
    [[nodiscard]] bool onScreen() const;
    Q_INVOKABLE void bringToFront(const QString& activationToken = {});
    void askForAttention();
    void answerShowRequest();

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
    void canvasChanged();
    void lastErrorChanged();
    void modalOpenChanged();
    void dialogsDismissed();
    void notedOutsideChanged();
    void dismissedNotesChanged();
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
    const std::unique_ptr<QSettings> m_settings;
    SessionCatalogModel& m_sessions;
    CanvasModel& m_canvasModel;
    WindowPlace m_place;
    WindowPlace m_notesPlace;
    QPointer<QWindow> m_window;
    QPointer<QWindow> m_notesWindow;
    bool m_notesOnTop = false;
    QHash<QObject*, QMetaObject::Connection> m_modals;

    /// The stage as the runtime steps it, and what the settings keep of it for this account.
    QJsonObject m_stage;
    QJsonObject m_saved;
    QString m_account;
    /// The stage already knows that the person uses what it shows.
    bool m_kept = false;
    QString m_selected;
    QStringList m_staged;
    StageLayoutMode m_mode = Focus;
    QStringList m_pins;
    QStringList m_unreadSection;
    QString m_canvas;
    bool m_canvasWide = false;
    qreal m_canvasWidth = 0;

    ActiveView m_activeView = Sessions;
    ActiveView m_workView = Sessions;
    SettingsSection m_settingsSection = General;
    bool m_focusesDeviceCode = false;
    bool m_sidebarOpen = true;
    bool m_projectsCollapsed = false;
    bool m_groupUnreads = false;
    qreal m_listWidth = 252;
    qreal m_dosiWidth = 420;
    bool m_dosiOn = true;
    bool m_dosiOpen = false;
    bool m_dosiTakesKeys = false;
    bool m_dosiCanvasShown = false;
    QString m_dosiCanvasComputer;
    QStringList m_notedOutside;
    QVariantMap m_dismissedNotes;
    QString m_error;

    /// Takes a choice that stays after a restart. False when it is the one already.
    bool keep(bool& held, bool value, const QString& key);
    void fail(const QString& error);
    [[nodiscard]] QJsonObject origin(const QString& id) const;
    [[nodiscard]] QJsonObject showing(const QString& id) const;
    /// Takes an action on the stage, and gives what else it did.
    QJsonArray step(const QJsonObject& action);
    void show(const QJsonObject& next);
    void save(const QJsonObject& saved);
    void reconcile();
    void updateUnreads();
};
}
