#include "presentation/WindowPlace.hpp"
#include <QDebug>
#include <QEvent>
#include <QGuiApplication>
#include <QScreen>
#include <QSettings>
#include <QWindow>
#include <algorithm>
#include <utility>

using namespace Qt::StringLiterals;

namespace kodosi {
WindowPlace::WindowPlace(QSettings& settings, QString group)
    : m_settings(settings)
    , m_group(std::move(group))
{
    m_soon.setSingleShot(true);
    m_soon.setInterval(500);
    connect(&m_soon, &QTimer::timeout, this, &WindowPlace::save);
    connect(qApp, &QCoreApplication::aboutToQuit, this, &WindowPlace::save);
}
void WindowPlace::attach(QWindow* window, const Start& start, std::optional<QSize> size)
{
    if (m_window)
        m_window->removeEventFilter(this);
    m_window = window;
    if (!window)
        return;
    const auto* screen = window->screen() ? window->screen() : QGuiApplication::primaryScreen();
    const QRect available = screen ? screen->availableGeometry() : QRect(QPoint(), start.size);
    window->setMinimumSize(start.smallest.boundedTo(available.size()));
    QRect geometry = m_settings
                         .value(m_group + u"/geometry"_s,
                             QRect(available.topLeft() + QPoint(start.inset, start.inset), start.size))
                         .toRect();
    if (size)
        geometry.setSize(*size);
    geometry.setSize(geometry.size().boundedTo(available.size()).expandedTo(window->minimumSize()));
    geometry.moveLeft(std::clamp(geometry.left(), available.left(), available.right() - geometry.width() + 1));
    geometry.moveTop(std::clamp(geometry.top(), available.top(), available.bottom() - geometry.height() + 1));
    window->setGeometry(geometry);
    m_geometry = geometry;
    window->installEventFilter(this);
    m_maximized = !size && m_settings.value(m_group + u"/maximized"_s, false).toBool();
    if (m_maximized)
        window->setWindowState(Qt::WindowMaximized);
}
// Qt reports the size and the state of a window one after the other, so this reads them once both are there.
void WindowPlace::save()
{
    m_soon.stop();
    if (!m_window || !std::exchange(m_unsaved, false))
        return;
    m_maximized = m_window->windowStates().testFlag(Qt::WindowMaximized);
    if (m_window->windowState() == Qt::WindowNoState)
        m_geometry = m_window->geometry();
    m_settings.setValue(m_group + u"/maximized"_s, m_maximized);
    m_settings.setValue(m_group + u"/geometry"_s, m_geometry);
    m_settings.sync();
    if (m_settings.status() != QSettings::NoError)
        qWarning() << "The place of a window was not saved:" << m_settings.status();
}
bool WindowPlace::eventFilter(QObject* object, QEvent* event)
{
    if (object != m_window)
        return QObject::eventFilter(object, event);
    switch (event->type()) {
    case QEvent::Move:
    case QEvent::Resize:
    case QEvent::WindowStateChange:
        if (m_window->isVisible()) {
            m_unsaved = true;
            m_soon.start();
        }
        break;
    case QEvent::Hide:
        save();
        break;
    case QEvent::Show:
        // On X11 a window that hides is no longer maximized, and it takes the size that it shows with as its own.
        if (m_maximized && !m_window->windowStates().testFlag(Qt::WindowMaximized)) {
            m_window->setGeometry(m_geometry);
            m_window->setWindowState(Qt::WindowMaximized);
        }
        break;
    default:
        break;
    }
    return QObject::eventFilter(object, event);
}
}
