#include "presentation/AppWindows.hpp"
#include "app/AppActivation.hpp"

#include <QEvent>
#include <QGuiApplication>
#include <QSettings>
#include <QWindow>

#include <utility>

using namespace Qt::StringLiterals;

namespace kodosi {

AppWindows::AppWindows(QSettings& settings)
    : m_settings(settings)
    , m_mainPlace(settings, u"window"_s)
    , m_notesPlace(settings, u"notesWindow"_s)
    , m_notesOnTop(settings.value(u"notesWindow/onTop"_s, false).toBool())
{
}

AppWindows::~AppWindows()
{
    m_mainPlace.save();
    m_notesPlace.save();
}

QWindow* AppWindows::main() const
{
    return m_main;
}

void AppWindows::attachMain(QWindow* window, std::optional<QSize> size)
{
    m_main = window;
    m_mainPlace.attach(window, { .size = QSize(1280, 820), .smallest = QSize(820, 560), .inset = 40 }, size);
    connect(window, &QWindow::activeChanged, this, &AppWindows::watchingChanged);
    connect(window, &QWindow::visibilityChanged, this, &AppWindows::onScreenChanged);
    window->installEventFilter(this);
    emit watchingChanged();
    emit onScreenChanged();
}

void AppWindows::attachNotes(QWindow* window)
{
    m_notes = window;
    m_notesPlace.attach(window, { .size = QSize(780, 720), .smallest = QSize(360, 420), .inset = 80 });
}

void AppWindows::setNotesOnTop(bool value)
{
    if (std::exchange(m_notesOnTop, value) == value)
        return;
    m_settings.setValue(u"notesWindow/onTop"_s, value);
    emit notesOnTopChanged();
}

bool AppWindows::watching() const
{
    return m_main && m_main->isActive();
}

bool AppWindows::onScreen() const
{
    return m_main && m_main->visibility() != QWindow::Hidden && m_main->visibility() != QWindow::Minimized;
}

void AppWindows::bringToFront(const QString& activationToken)
{
    if (!m_main)
        return;
    if (m_main->windowStates() & Qt::WindowMinimized)
        m_main->setWindowStates(m_main->windowStates() & ~Qt::WindowMinimized);
    m_main->setVisible(true);
    withActivationToken(activationToken, [this] {
        m_main->raise();
        m_main->requestActivate();
    });
}

void AppWindows::askForAttention()
{
    if (!m_main)
        return;
    m_main->setVisible(true);
    m_main->alert(0);
}

void AppWindows::answerShowRequest()
{
    const bool inNotes = m_notes && m_notes->isActive();
    if (QGuiApplication::applicationState() == Qt::ApplicationActive && !inNotes)
        bringToFront();
    else
        askForAttention();
}

void AppWindows::setModalVisible(QObject* modal, bool visible)
{
    if (!modal)
        return;
    const bool wasOpen = modalOpen();
    if (visible && !m_modals.contains(modal))
        m_modals.insert(modal, connect(modal, &QObject::destroyed, this, [this, modal] { setModalVisible(modal, false); }));
    else if (!visible)
        disconnect(m_modals.take(modal));
    if (wasOpen != modalOpen())
        emit modalOpenChanged();
}

void AppWindows::dismissDialogs()
{
    if (modalOpen())
        emit dialogsDismissed();
}

bool AppWindows::eventFilter(QObject* object, QEvent* event)
{
    if (object == m_main && event->type() == QEvent::KeyPress)
        emit typed();
    return QObject::eventFilter(object, event);
}

}
