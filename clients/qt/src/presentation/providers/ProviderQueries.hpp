#pragma once

#include <QJsonObject>
#include <QObject>

#include <functional>

namespace kodosi {
class CommandSink;

class ProviderQueries : public QObject {
    Q_OBJECT
    Q_PROPERTY(bool busy READ busy NOTIFY statusChanged FINAL)
    Q_PROPERTY(QString error MEMBER m_error NOTIFY statusChanged FINAL)

public:
    explicit ProviderQueries(CommandSink& commands, QObject* parent = nullptr);

    [[nodiscard]] bool busy() const;

signals:
    void statusChanged();

protected:
    /// Asks the provider of a folder. A question takes the place of an earlier one of its type.
    void request(QLatin1StringView type, const QString& provider, const QString& directory, QJsonObject fields,
        std::function<void(const QJsonObject&)> receive);
    void clearQueries();

    QString m_error;

private:
    CommandSink& m_commands;
};
}
