#include "platform/Presence.hpp"

#include "runtime/CommandSink.hpp"

#include <QCoreApplication>
#include <QEvent>
#include <QMetaEnum>

#include <utility>

Q_LOGGING_CATEGORY(kodosiPresence, "kodosi.presence")

using namespace Qt::StringLiterals;

namespace kodosi {

PresenceReporter::PresenceReporter(CommandSink& commands, PresenceSource& source)
    : m_commands(commands)
    , m_source(source)
{
    m_next.setSingleShot(true);
    connect(&m_next, &QTimer::timeout, this, &PresenceReporter::decide);
    connect(&m_source, &PresenceSource::changed, this, &PresenceReporter::decide);
    m_kodosiInput.start();
    QCoreApplication::instance()->installEventFilter(this);
}

void PresenceReporter::connected(int awaySeconds)
{
    disconnected();
    if (awaySeconds > 0) {
        m_awayTime = std::chrono::seconds(awaySeconds);
        m_source.setAwayTime(*m_awayTime);
    }
    decide();
}

void PresenceReporter::disconnected()
{
    m_next.stop();
    m_reported.reset();
    m_awayTime.reset();
}

void PresenceReporter::setActive(bool active)
{
    if (std::exchange(m_active, active) != active)
        decide();
}

bool PresenceReporter::eventFilter(QObject* watched, QEvent* event)
{
    switch (event->type()) {
    case QEvent::KeyPress:
    case QEvent::MouseButtonPress:
    case QEvent::MouseMove:
    case QEvent::Wheel:
    case QEvent::TouchBegin:
    case QEvent::TabletPress:
        m_kodosiInput.restart();
        if (m_reported == Presence::Idle)
            decide();
        break;
    default:
        break;
    }
    return QObject::eventFilter(watched, event);
}

bool PresenceReporter::quietForRestart() const
{
    const auto state = m_awayTime ? decision().state : Presence::Here;
    return state == Presence::Idle || state == Presence::Away;
}

PresenceReporter::Decision PresenceReporter::decision() const
{
    if (m_source.away())
        return { .state = Presence::Away, .next = std::nullopt };
    if (const auto age = m_kodosiInput.durationElapsed(); m_active && age < *m_awayTime)
        return { .state = Presence::Kodosi, .next = std::chrono::ceil<std::chrono::milliseconds>(*m_awayTime - age) };
    const auto input = m_source.input();
    if (!input || input->quiet)
        return { .state = Presence::Idle, .next = input ? input->readAgainIn : std::nullopt };
    return { .state = m_active ? Presence::Kodosi : Presence::Here, .next = input->readAgainIn };
}

void PresenceReporter::decide()
{
    m_next.stop();
    if (!m_awayTime)
        return;
    const auto current = decision();
    if (current.next)
        m_next.start(*current.next);
    if (m_reported == current.state)
        return;
    const auto word = QString::fromLatin1(QMetaEnum::fromType<Presence>().valueToKey(int(current.state))).toLower();
    if (!m_commands.send("app.presence"_L1, { { u"state"_s, word } })) {
        m_next.start(std::chrono::seconds(1));
        return;
    }
    m_reported = current.state;
    qCInfo(kodosiPresence).noquote() << "The person is" << word;
}

}
