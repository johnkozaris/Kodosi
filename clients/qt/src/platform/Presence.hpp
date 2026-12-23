#pragma once

#include <QElapsedTimer>
#include <QLoggingCategory>
#include <QObject>
#include <QTimer>

#include <chrono>
#include <optional>

Q_DECLARE_LOGGING_CATEGORY(kodosiPresence)

namespace kodosi {

class CommandSink;

/// What the system knows about the person at this computer.
class PresenceSource : public QObject {
    Q_OBJECT

public:
    struct Input {
        bool quiet = false;
        std::optional<std::chrono::milliseconds> readAgainIn;
    };

    using QObject::QObject;

    /// Input into any program. Nothing when the system does not tell.
    [[nodiscard]] virtual std::optional<Input> input() = 0;
    [[nodiscard]] virtual bool away() const = 0;
    virtual void setAwayTime(std::chrono::milliseconds time) = 0;

signals:
    void changed();
};

/// Tells the host whether the person is there, so that it notifies the device that they use.
class PresenceReporter final : public QObject {
    Q_OBJECT

public:
    PresenceReporter(CommandSink& commands, PresenceSource& source);

    /// A host is there. A person is away after this many seconds without input.
    void connected(int awaySeconds);
    void disconnected();
    void setActive(bool active);
    [[nodiscard]] bool quietForRestart() const;

protected:
    bool eventFilter(QObject* watched, QEvent* event) override;

private:
    /// The words are those of the protocol.
    enum class Presence { Kodosi, Here, Idle, Away };
    Q_ENUM(Presence)
    struct Decision {
        Presence state = Presence::Away;
        std::optional<std::chrono::milliseconds> next;
    };

    CommandSink& m_commands;
    PresenceSource& m_source;
    QTimer m_next;
    QElapsedTimer m_kodosiInput;
    std::optional<std::chrono::milliseconds> m_awayTime;
    std::optional<Presence> m_reported;
    bool m_active = false;

    [[nodiscard]] Decision decision() const;
    void decide();
};

}
