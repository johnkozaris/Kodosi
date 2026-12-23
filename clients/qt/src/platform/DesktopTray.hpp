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

public:
    explicit DesktopTray(DesktopSettings& settings);
    ~DesktopTray() override;

    [[nodiscard]] bool available() const { return m_icon != nullptr; }
    /// Says whether Notes can open, and whether an agent works in a window of this computer.
    void offer(bool notes, bool stopControl);

signals:
    void openRequested();
    void notesRequested();
    void stopControlRequested();
    void quitRequested();

private:
    DesktopSettings& m_settings;
    std::unique_ptr<QMenu> m_menu;
    std::unique_ptr<QSystemTrayIcon> m_icon;
    QAction* m_notes = nullptr;
    QAction* m_stopControl = nullptr;

    void follow();
};

}
