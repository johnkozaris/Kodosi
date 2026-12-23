#pragma once

#include "platform/Presence.hpp"
#include "platform/linux/IdleWatch.hpp"

#include <QDBusConnection>
#include <QStringList>
#include <QVariantMap>

#include <memory>

namespace kodosi {

class LinuxPresenceSource final : public PresenceSource {
    Q_OBJECT

public:
    LinuxPresenceSource();
    ~LinuxPresenceSource() override;

    [[nodiscard]] std::optional<Input> input() override
    {
        return m_idle ? std::optional(Input { .quiet = m_quiet, .readAgainIn = std::nullopt }) : std::nullopt;
    }
    [[nodiscard]] bool away() const override { return m_locked || m_inactive || m_sleeping; }
    void setAwayTime(std::chrono::milliseconds time) override;

private slots:
    void prepareForSleep(bool start);
    void sessionChanged(const QString& interface, const QVariantMap& changed, const QStringList& invalidated);

private:
    QDBusConnection m_system;
    QString m_session;
    std::unique_ptr<IdleWatch> m_idle;
    bool m_quiet = false;
    bool m_locked = false;
    bool m_inactive = false;
    bool m_sleeping = false;

    void readSession();
    void follow(const QVariantMap& facts);
    void set(bool& fact, bool value);
};

}
