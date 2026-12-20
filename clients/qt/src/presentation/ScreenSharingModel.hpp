#pragma once

#include <QHash>
#include <QJsonObject>
#include <QObject>
#include <QVariantMap>

namespace kodosi {
class CommandDispatcher;

/// Whether this computer lets a session show its screen, and what the system still has to allow for it.
class ScreenSharingModel final : public QObject {
    Q_OBJECT
    Q_PROPERTY(QVariantMap sharing READ sharing NOTIFY changed FINAL)
    Q_PROPERTY(QString problem READ problem NOTIFY changed FINAL)

public:
    explicit ScreenSharingModel(CommandDispatcher& commands, QObject* parent = nullptr);

    [[nodiscard]] QVariantMap sharing() const { return m_sharing; }
    [[nodiscard]] QString problem() const { return m_problem; }
    Q_INVOKABLE void refresh();
    Q_INVOKABLE void allow(bool allowed);

    void apply(const QJsonObject& event);
    void abandonPending(const QString& message);
    void reset();

signals:
    void changed();

private:
    CommandDispatcher& m_commands;
    QVariantMap m_sharing;
    QString m_problem;
    QHash<QString, QString> m_requests;

    void ask(const QString& type, QJsonObject fields = {});
};
}
