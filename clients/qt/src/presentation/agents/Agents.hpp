#pragma once

#include <QObject>
#include <QString>

namespace kodosi {

/// The names of the coding agents that Kodosi knows.
class Agents final : public QObject {
    Q_OBJECT

public:
    /// Whether the program of a session is an agent.
    Q_INVOKABLE [[nodiscard]] static bool knows(const QString& program);
    /// The agent that a program is, or "shell".
    Q_INVOKABLE [[nodiscard]] static QString kind(const QString& program);
    /// The agent that a person's or a program's words name, or "shell".
    Q_INVOKABLE [[nodiscard]] static QString kindNamed(const QString& name);
    Q_INVOKABLE [[nodiscard]] static QString label(const QString& kind);
    Q_INVOKABLE [[nodiscard]] static QString effort(const QString& id);
    /// What it means to open an agent as a chat or in the terminal.
    Q_INVOKABLE [[nodiscard]] static QString opening(bool ownChat, bool chat);
};

}
