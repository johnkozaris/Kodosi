#pragma once

#include <QJsonObject>
#include <QList>
#include <QObject>

#include <functional>

namespace kodosi {
class CommandDispatcher;

class ProviderQueries : public QObject {
    Q_OBJECT
    Q_PROPERTY(bool busy READ busy NOTIFY statusChanged FINAL)
    Q_PROPERTY(QString error READ error NOTIFY statusChanged FINAL)

public:
    explicit ProviderQueries(CommandDispatcher& commands, QObject* parent = nullptr);

    bool busy() const { return !m_pending.isEmpty(); }
    QString error() const { return m_error; }

    void apply(const QJsonObject& event);
    void abandonPending(const QString& message);

signals:
    void statusChanged();

protected:
    using Receiver = std::function<void(const QJsonObject&)>;
    void request(const QString& operation, const QString& provider, const QString& directory,
        QJsonObject fields, Receiver receive);
    void clearQueries();

    QString m_error;

private:
    struct Pending {
        QString operation;
        QString id;
        Receiver receive;
    };
    CommandDispatcher& m_commands;
    QList<Pending> m_pending;
};
}
