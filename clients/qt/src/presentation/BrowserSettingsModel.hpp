#pragma once

#include <QJsonObject>
#include <QObject>
#include <QVariantMap>

#include <functional>

namespace kodosi {
class CommandSink;

/// The shared browser's settings on this computer: its engine, its privacy choices and the sign-ins copied into it.
class BrowserSettingsModel final : public QObject {
    Q_OBJECT
    /// What the runtime says about the browser. Empty until it answered.
    Q_PROPERTY(QVariantMap status MEMBER m_status NOTIFY changed FINAL)
    /// The step that is underway, and what the last ones did.
    Q_PROPERTY(QString work MEMBER m_work NOTIFY changed FINAL)
    Q_PROPERTY(QVariantMap done MEMBER m_done NOTIFY changed FINAL)
    Q_PROPERTY(QString problem MEMBER m_problem NOTIFY changed FINAL)

public:
    explicit BrowserSettingsModel(CommandSink& commands, QObject* parent = nullptr);

    Q_INVOKABLE void open();
    Q_INVOKABLE void refresh();
    Q_INVOKABLE void get();
    Q_INVOKABLE void copySignIns(const QString& source, const QString& domain, bool allSites);
    Q_INVOKABLE void forgetSignIns();
    Q_INVOKABLE void removeBrowsingData();
    /// Saves these privacy choices. The others stay as they are.
    Q_INVOKABLE void choose(const QVariantMap& choices);

signals:
    void changed();

private:
    CommandSink& m_commands;
    QVariantMap m_status;
    QString m_work;
    QVariantMap m_done;
    QString m_problem;
    /// The engine before a check for a newer one, until the status after it is known.
    QString m_checked;

    void step(const QString& key, QLatin1StringView type, QJsonObject fields, std::function<void(const QJsonObject&)> done);
};
}
