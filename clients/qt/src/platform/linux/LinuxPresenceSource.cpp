#include "platform/linux/LinuxPresenceSource.hpp"

#include <QDBusConnectionInterface>
#include <QDBusMessage>
#include <QDBusObjectPath>
#include <QDBusReply>
#include <QGuiApplication>
#include <QtWaylandClient/QWaylandClientExtensionTemplate>

#include "qwayland-ext-idle-notify-v1.h"

#include <optional>
#include <utility>

using namespace Qt::StringLiterals;

namespace kodosi {
namespace {

const auto login = u"org.freedesktop.login1"_s;
const auto loginPath = u"/org/freedesktop/login1"_s;
const auto loginManager = u"org.freedesktop.login1.Manager"_s;
const auto loginSession = u"org.freedesktop.login1.Session"_s;
const auto lockedHint = u"LockedHint"_s;
const auto active = u"Active"_s;
const auto properties = u"org.freedesktop.DBus.Properties"_s;
const auto mutter = u"org.gnome.Mutter.IdleMonitor"_s;
const auto mutterPath = u"/org/gnome/Mutter/IdleMonitor/Core"_s;

template <typename Answer>
std::optional<Answer> ask(const QDBusConnection& bus, QDBusMessage request, const QVariantList& arguments = {})
{
    request.setArguments(arguments);
    const QDBusReply<Answer> reply = bus.call(request, QDBus::Block, 1000);
    return reply.isValid() ? std::optional(reply.value()) : std::nullopt;
}

class IdleNotifier final : public QWaylandClientExtensionTemplate<IdleNotifier>, public QtWayland::ext_idle_notifier_v1 {
public:
    IdleNotifier()
        : QWaylandClientExtensionTemplate<IdleNotifier>(2)
    {
        initialize();
    }

    ~IdleNotifier() override
    {
        if (isActive())
            destroy();
    }
};

class IdleNotification final : public QtWayland::ext_idle_notification_v1 {
public:
    IdleNotification(::ext_idle_notification_v1* notification, IdleWatch::Quiet quiet)
        : QtWayland::ext_idle_notification_v1(notification)
        , m_quiet(std::move(quiet))
    {
    }

    ~IdleNotification() override { destroy(); }

protected:
    void ext_idle_notification_v1_idled() override { m_quiet(true); }
    void ext_idle_notification_v1_resumed() override { m_quiet(false); }

private:
    IdleWatch::Quiet m_quiet;
};

class WaylandIdleWatch final : public IdleWatch {
public:
    WaylandIdleWatch(std::unique_ptr<IdleNotifier> notifier, wl_seat* seat, Quiet quiet)
        : m_notifier(std::move(notifier))
        , m_seat(seat)
        , m_quiet(std::move(quiet))
    {
    }

    void watch(std::chrono::milliseconds quietTime) override
    {
        m_notification.reset();
        m_quiet(false);
        const auto timeout = static_cast<uint32_t>(quietTime.count());
        m_notification = std::make_unique<IdleNotification>(
            m_notifier->QtWayland::ext_idle_notifier_v1::version() >= 2
                ? m_notifier->get_input_idle_notification(timeout, m_seat)
                : m_notifier->get_idle_notification(timeout, m_seat),
            m_quiet);
    }

private:
    std::unique_ptr<IdleNotifier> m_notifier;
    std::unique_ptr<IdleNotification> m_notification;
    wl_seat* m_seat;
    Quiet m_quiet;
};

class MutterIdleWatch final : public QObject, public IdleWatch {
    Q_OBJECT

public:
    MutterIdleWatch(const QDBusConnection& bus, Quiet quiet)
        : m_bus(bus)
        , m_quiet(std::move(quiet))
    {
        m_bus.connect(mutter, mutterPath, mutter, u"WatchFired"_s, this, SLOT(fired(uint)));
    }

    ~MutterIdleWatch() override
    {
        remove(m_idleWatch);
        remove(m_activeWatch);
    }

    void watch(std::chrono::milliseconds quietTime) override
    {
        const auto time = quint64(quietTime.count());
        remove(std::exchange(m_idleWatch, 0));
        remove(std::exchange(m_activeWatch, 0));
        m_idleWatch = ask<uint>(m_bus, method(u"AddIdleWatch"_s), { time }).value_or(0);
        setQuiet(ask<quint64>(m_bus, method(u"GetIdletime"_s)).value_or(0) >= time);
    }

private slots:
    void fired(uint watch)
    {
        if (watch == m_idleWatch) {
            setQuiet(true);
        } else if (watch == m_activeWatch) {
            m_activeWatch = 0;
            setQuiet(false);
        }
    }

private:
    QDBusConnection m_bus;
    Quiet m_quiet;
    uint m_idleWatch = 0;
    uint m_activeWatch = 0;

    static QDBusMessage method(const QString& name)
    {
        return QDBusMessage::createMethodCall(mutter, mutterPath, mutter, name);
    }

    void remove(uint watch)
    {
        if (!watch)
            return;
        auto request = method(u"RemoveWatch"_s);
        request.setArguments({ watch });
        m_bus.call(request, QDBus::NoBlock);
    }

    void setQuiet(bool quiet)
    {
        if (quiet && m_activeWatch == 0)
            m_activeWatch = ask<uint>(m_bus, method(u"AddUserActiveWatch"_s)).value_or(0);
        m_quiet(quiet);
    }
};

std::unique_ptr<IdleWatch> waylandIdleWatch(IdleWatch::Quiet quiet)
{
    auto* wayland = qGuiApp->nativeInterface<QNativeInterface::QWaylandApplication>();
    if (!QGuiApplication::platformName().startsWith("wayland"_L1) || !wayland || !wayland->seat())
        return nullptr;
    auto notifier = std::make_unique<IdleNotifier>();
    if (!notifier->isActive())
        return nullptr;
    qCInfo(kodosiPresence).noquote() << "The Wayland compositor gives ext-idle-notify version"
                                     << notifier->QtWayland::ext_idle_notifier_v1::version();
    return std::make_unique<WaylandIdleWatch>(std::move(notifier), wayland->seat(), std::move(quiet));
}

std::unique_ptr<IdleWatch> mutterIdleWatch(IdleWatch::Quiet quiet)
{
    const auto bus = QDBusConnection::sessionBus();
    if (!bus.isConnected() || !bus.interface() || !bus.interface()->isServiceRegistered(mutter))
        return nullptr;
    return std::make_unique<MutterIdleWatch>(bus, std::move(quiet));
}

}

LinuxPresenceSource::LinuxPresenceSource()
    : m_system(QDBusConnection::systemBus())
{
    const auto quiet = [this](bool value) { set(m_quiet, value); };
    for (const auto& [from, watch] : { std::pair("the Wayland compositor", &waylandIdleWatch), std::pair("GNOME", &mutterIdleWatch),
             std::pair("the X server", &x11IdleWatch) }) {
        m_idle = watch(quiet);
        if (m_idle) {
            qCInfo(kodosiPresence).noquote() << "Input times come from" << from;
            break;
        }
    }
    if (!m_idle)
        qCInfo(kodosiPresence).noquote() << "The desktop gives no input times; only input into Kodosi counts";

    m_system.connect(login, loginPath, loginManager, u"PrepareForSleep"_s, this, SLOT(prepareForSleep(bool)));
    const auto session = ask<QDBusObjectPath>(
        m_system, QDBusMessage::createMethodCall(login, loginPath, loginManager, u"GetSession"_s), { u"auto"_s });
    if (!session)
        return;
    m_session = session->path();
    m_system.connect(login, m_session, properties, u"PropertiesChanged"_s, this,
        SLOT(sessionChanged(QString,QVariantMap,QStringList)));
    readSession();
}

LinuxPresenceSource::~LinuxPresenceSource() = default;

void LinuxPresenceSource::setAwayTime(std::chrono::milliseconds time)
{
    if (m_idle)
        m_idle->watch(time);
}

void LinuxPresenceSource::readSession()
{
    follow(ask<QVariantMap>(m_system, QDBusMessage::createMethodCall(login, m_session, properties, u"GetAll"_s), { loginSession })
            .value_or(QVariantMap {}));
}

void LinuxPresenceSource::follow(const QVariantMap& facts)
{
    set(m_locked, facts.value(lockedHint, m_locked).toBool());
    set(m_inactive, !facts.value(active, !m_inactive).toBool());
}

void LinuxPresenceSource::prepareForSleep(bool start)
{
    set(m_sleeping, start);
}

void LinuxPresenceSource::sessionChanged(const QString& interface, const QVariantMap& changed, const QStringList& invalidated)
{
    if (interface != loginSession)
        return;
    follow(changed);
    if (invalidated.contains(lockedHint) || invalidated.contains(active))
        readSession();
}

void LinuxPresenceSource::set(bool& fact, bool value)
{
    if (std::exchange(fact, value) != value)
        emit changed();
}

}

#include "LinuxPresenceSource.moc"
