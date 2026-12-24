#include "platform/DesktopTray.hpp"

#include "presentation/settings/DesktopSettings.hpp"

#include <QAction>
#include <QIcon>
#include <QMenu>
#include <QSystemTrayIcon>

using namespace Qt::StringLiterals;

namespace kodosi {

DesktopTray::DesktopTray(DesktopSettings& settings)
    : m_settings(settings)
{
    if (!QSystemTrayIcon::isSystemTrayAvailable())
        return;
    m_menu = std::make_unique<QMenu>();
    m_menu->addAction(tr("Open Kodosi"), this, &DesktopTray::openRequested);
    m_notes = m_menu->addAction(tr("Notes"), this, &DesktopTray::notesRequested);
    m_stopControl = m_menu->addAction(tr("Stop control"), this, &DesktopTray::stopControlRequested);
    m_menu->addSeparator();
    m_menu->addAction(tr("Quit Kodosi"), this, &DesktopTray::quitRequested);
    m_icon = std::make_unique<QSystemTrayIcon>(QIcon(u":/kodosi/kodosi-tray.svg"_s));
    m_icon->setToolTip(u"Kodosi"_s);
    m_icon->setContextMenu(m_menu.get());
    connect(m_icon.get(), &QSystemTrayIcon::activated, this, [this](QSystemTrayIcon::ActivationReason reason) {
        if (reason == QSystemTrayIcon::Trigger || reason == QSystemTrayIcon::DoubleClick)
            emit openRequested();
    });
    connect(&m_settings, &DesktopSettings::changed, this, &DesktopTray::follow);
    offer(false, false);
}

DesktopTray::~DesktopTray() = default;

void DesktopTray::offer(bool notes, bool stopControl)
{
    if (!m_icon)
        return;
    m_notes->setVisible(notes);
    m_stopControl->setVisible(stopControl);
    follow();
}

void DesktopTray::follow()
{
    m_icon->setVisible(m_settings.keepRunning() || m_stopControl->isVisible());
}

}
