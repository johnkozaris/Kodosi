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

enum class Presence { Kodosi, Here, Idle, Away };

class PresenceSource : public QObject {
    Q_OBJECT

public:
    struct Input {
        bool quiet = false;
        std::optional<std::chrono::milliseconds> readAgainIn;
    };

    using QObject::QObject;

    [[nodiscard]] virtual bool reportsInput() const = 0;
    [[nodiscard]] virtual Input input() = 0;
    [[nodiscard]] virtual bool away() const = 0;
    virtual void setAwayTime(std::chrono::milliseconds time) = 0;

signals:
    void changed();
};

struct PresenceFacts {
    bool active = false;
    bool away = false;
    std::optional<PresenceSource::Input> system;
    std::chrono::milliseconds kodosiInputAge {};
};

struct PresenceDecision {
    Presence state = Presence::Away;
    std::optional<std::chrono::milliseconds> next;

    bool operator==(const PresenceDecision&) const = default;
};

[[nodiscard]] PresenceDecision decidePresence(const PresenceFacts& facts, std::chrono::milliseconds awayTime);

/// Tells the host whether the person is there, so that it notifies the device that they use.
class PresenceReporter final : public QObject {
    Q_OBJECT

public:
    PresenceReporter(CommandSink& commands, PresenceSource& source, QObject* parent = nullptr);

    /// A host is there. A person is away after this many seconds without input.
    void connected(int awaySeconds);
    void disconnected();
    void setActive(bool active);
    [[nodiscard]] bool quietForRestart() const;

protected:
    bool eventFilter(QObject* watched, QEvent* event) override;

private:
    CommandSink& m_commands;
    PresenceSource& m_source;
    QTimer m_next;
    QElapsedTimer m_kodosiInput;
    std::optional<std::chrono::milliseconds> m_awayTime;
    std::optional<Presence> m_reported;
    bool m_active = false;

    [[nodiscard]] PresenceDecision decision() const;
    void decide();
};

}
