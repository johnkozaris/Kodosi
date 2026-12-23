#pragma once

#include <QJsonValue>
#include <QObject>
#include <QString>

#include <optional>

namespace kodosi {
class CommandSink;

/// One of the texts that a person writes for Dosi. An edit that is not saved stays until it is.
class DosiFile final : public QObject {
    Q_OBJECT
    Q_PROPERTY(QString name READ name CONSTANT FINAL)
    Q_PROPERTY(QString text READ text WRITE setText NOTIFY changed FINAL)
    Q_PROPERTY(bool edited READ edited NOTIFY changed FINAL)
    Q_PROPERTY(bool loaded READ loaded NOTIFY changed FINAL)
    Q_PROPERTY(bool dirty READ dirty NOTIFY changed FINAL)
    Q_PROPERTY(bool saving READ saving NOTIFY changed FINAL)
    Q_PROPERTY(QString message READ message NOTIFY changed FINAL)

public:
    DosiFile(CommandSink& commands, QString name);

    [[nodiscard]] QString name() const { return m_name; }
    [[nodiscard]] QString text() const { return m_text; }
    void setText(const QString& text);
    [[nodiscard]] bool edited() const { return m_stored && m_stored->edited; }
    [[nodiscard]] bool loaded() const { return m_stored.has_value(); }
    [[nodiscard]] bool dirty() const { return m_stored && (!m_problem.isEmpty() || m_text != m_stored->text); }
    [[nodiscard]] bool saving() const;
    [[nodiscard]] QString message() const { return m_message.isEmpty() ? m_problem : m_message; }
    /// Why Dosi cannot use the text that is stored.
    void setProblem(const QString& problem);

    Q_INVOKABLE void load(bool discardEdits = false);
    Q_INVOKABLE void save();
    Q_INVOKABLE void restore();
    void reset();

signals:
    void changed();

private:
    struct Stored {
        QString text;
        QString revision;
        bool edited;
    };

    CommandSink& m_commands;
    const QString m_name;
    QString m_text;
    std::optional<Stored> m_stored;
    QString m_message;
    QString m_problem;

    /// Writes the text, or the text that Kodosi ships.
    void write(const QJsonValue& text);
    void receive(const QJsonObject& file, const QString& asked);
};

}
