#pragma once

#include <QMenu>
#include <QObject>
#include <QSystemTrayIcon>

#include <optional>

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

    [[nodiscard]] bool available() const { return m_icon.has_value(); }

signals:
    void openRequested();
    void notesRequested();
    void stopControlRequested();
    void quitRequested();
    void changed();

private:
    DesktopSettings& m_settings;
    QMenu m_menu;
    std::optional<QSystemTrayIcon> m_icon;
    QAction* m_notes = nullptr;
    QAction* m_stopControl = nullptr;
    bool m_controlling = false;
    bool m_notesOffered = false;

    void follow();
};

}
