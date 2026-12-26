#pragma once

#include <QObject>
#include <QStringList>
#include <QVariantMap>

class QSettings;

namespace kodosi {
class SessionCatalogModel;

/// Where the person is in the window: the page, the sidebar, and Dosi's panel.
class WorkbenchModel final : public QObject {
    Q_OBJECT
    Q_PROPERTY(Page page READ page WRITE setPage NOTIFY pageChanged FINAL)
    Q_PROPERTY(SettingsSection settingsSection MEMBER m_settingsSection NOTIFY settingsSectionChanged FINAL)
    Q_PROPERTY(bool focusesDeviceCode MEMBER m_focusesDeviceCode NOTIFY focusesDeviceCodeChanged FINAL)
    Q_PROPERTY(bool sidebarOpen READ sidebarOpen WRITE setSidebarOpen NOTIFY sidebarOpenChanged FINAL)
    Q_PROPERTY(qreal sidebarWidth READ sidebarWidth NOTIFY sidebarWidthChanged FINAL)
    Q_PROPERTY(bool projectsCollapsed MEMBER m_projectsCollapsed WRITE setProjectsCollapsed NOTIFY projectsCollapsedChanged FINAL)
    Q_PROPERTY(bool dosiOpen READ dosiOpen WRITE setDosiOpen NOTIFY dosiOpenChanged FINAL)
    Q_PROPERTY(bool dosiCanvasShown READ dosiCanvasShown WRITE setDosiCanvasShown NOTIFY dosiCanvasChanged FINAL)
    Q_PROPERTY(QString dosiCanvasComputer READ dosiCanvasComputer WRITE setDosiCanvasComputer NOTIFY dosiCanvasChanged FINAL)
    Q_PROPERTY(bool dosiTakesKeys READ dosiTakesKeys MEMBER m_dosiTakesKeys NOTIFY dosiTakesKeysChanged FINAL)
    Q_PROPERTY(QStringList notedOutside MEMBER m_notedOutside NOTIFY notedOutsideChanged FINAL)
    Q_PROPERTY(QVariantMap dismissedNotes MEMBER m_dismissedNotes NOTIFY dismissedNotesChanged FINAL)

public:
    enum Page { Sessions, Projects, People, Settings };
    Q_ENUM(Page)
    /// The sections of Settings, in the order both desktop apps show them.
    enum SettingsSection { General, Terminal, Agents, Dosi, Browser, Documents, Account, Shortcuts };
    Q_ENUM(SettingsSection)

    WorkbenchModel(QSettings& settings, SessionCatalogModel& sessions);

    [[nodiscard]] Page page() const { return m_page; }
    void setPage(Page value);
    /// Opens Settings or Friends, or leaves it when it is already in front: the key that opened a page closes it.
    Q_INVOKABLE void togglePage(Page page);
    /// Settings and Friends give the window back to the sessions or the project that had it.
    Q_INVOKABLE void leavePage();
    /// Opens Settings at a section. To approve a device, the Account section puts the keyboard in its code field.
    Q_INVOKABLE void showSettings(SettingsSection section, bool focusesDeviceCode = false);

    [[nodiscard]] bool sidebarOpen() const { return m_sidebarOpen; }
    void setSidebarOpen(bool value);
    [[nodiscard]] qreal sidebarWidth() const;
    Q_INVOKABLE void resizeSidebar(qreal width);
    void setProjectsCollapsed(bool value);

    [[nodiscard]] bool dosiOpen() const { return m_dosiOpen; }
    /// The sidebar shows the conversation with Dosi in place of the sessions.
    [[nodiscard]] bool showsDosi() const { return m_dosiOpen && m_sidebarOpen; }
    void setDosiOpen(bool value);
    void openDosi();
    void toggleDosi();
    [[nodiscard]] bool dosiCanvasShown() const { return m_dosiCanvasShown; }
    void setDosiCanvasShown(bool value);
    [[nodiscard]] QString dosiCanvasComputer() const { return m_dosiCanvasComputer; }
    void setDosiCanvasComputer(const QString& value);
    void showDosiCanvas(const QString& computer);
    [[nodiscard]] bool dosiTakesKeys() const { return m_dosiTakesKeys; }

    /// The person knows that the agent of this session was started by hand.
    Q_INVOKABLE void noteOutside(const QString& id);
    Q_INVOKABLE void dismissNote(const QString& id, const QString& note);
    /// Forgets what belongs to the account.
    void reset();

signals:
    void pageChanged();
    void settingsSectionChanged();
    void focusesDeviceCodeChanged();
    void sidebarOpenChanged();
    void sidebarWidthChanged();
    void projectsCollapsedChanged();
    void dosiOpenChanged();
    void dosiCanvasChanged();
    void dosiTakesKeysChanged();
    void notedOutsideChanged();
    void dismissedNotesChanged();

private:
    QSettings& m_settings;
    SessionCatalogModel& m_sessions;
    Page m_page = Sessions;
    /// Where the work was before Settings or Friends took the window.
    Page m_workPage = Sessions;
    SettingsSection m_settingsSection = General;
    bool m_focusesDeviceCode = false;
    bool m_sidebarOpen;
    qreal m_listWidth;
    qreal m_dosiWidth;
    bool m_projectsCollapsed;
    bool m_dosiOpen;
    bool m_dosiTakesKeys = false;
    bool m_dosiCanvasShown = false;
    QString m_dosiCanvasComputer;
    QStringList m_notedOutside;
    QVariantMap m_dismissedNotes;

    /// Takes a choice that stays after a restart. False when it is the one already.
    bool keep(bool& held, bool value, const QString& key);
    void followSessions();
};

}
