#pragma once

#include <QJsonObject>
#include <QObject>
#include <QVariantMap>

namespace kodosi {
class CommandSink;

/// Whether this computer lets a session show its screen, and what the system still has to allow for it.
class ScreenSharingModel final : public QObject {
    Q_OBJECT
    Q_PROPERTY(QVariantMap sharing MEMBER m_sharing NOTIFY changed FINAL)
    Q_PROPERTY(QString problem MEMBER m_problem NOTIFY changed FINAL)

public:
    explicit ScreenSharingModel(CommandSink& commands, QObject* parent = nullptr);

    Q_INVOKABLE void refresh();
    Q_INVOKABLE void allow(bool allowed);

signals:
    void changed();

private:
    CommandSink& m_commands;
    QVariantMap m_sharing;
    QString m_problem;

    void ask(QLatin1StringView type, QJsonObject fields = {});
};
}
