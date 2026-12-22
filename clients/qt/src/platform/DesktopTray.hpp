#pragma once

#include <QObject>

#include <memory>

class QAction;
class QMenu;
class QSystemTrayIcon;

namespace kodosi {

class DesktopSettings;

/// The icon of the app in the system tray, where the desktop has one.
class DesktopTray final : public QObject {
    Q_OBJECT
    Q_PROPERTY(bool available READ available CONSTANT FINAL)
    Q_PROPERTY(bool notesOffered MEMBER m_notesOffered NOTIFY changed FINAL)
    Q_PROPERTY(bool controlling MEMBER m_controlling NOTIFY changed FINAL)

public:
    explicit DesktopTray(DesktopSettings& settings);
    ~DesktopTray() override;

    [[nodiscard]] bool available() const { return m_icon != nullptr; }

signals:
    void openRequested();
    void notesRequested();
    void stopControlRequested();
    void quitRequested();
    void changed();

private:
    DesktopSettings& m_settings;
    std::unique_ptr<QMenu> m_menu;
    std::unique_ptr<QSystemTrayIcon> m_icon;
    QAction* m_notes = nullptr;
    QAction* m_stopControl = nullptr;
    bool m_controlling = false;
    bool m_notesOffered = false;

    void follow();
};

}
