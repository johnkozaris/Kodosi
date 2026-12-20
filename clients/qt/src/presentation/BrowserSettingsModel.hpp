#pragma once

#include <QJsonObject>
#include <QObject>
#include <QStringList>
#include <QVariantMap>

#include <optional>

namespace kodosi {
class CommandDispatcher;

/// The shared browser's settings on this computer: its engine, its privacy choices and the sign-ins copied into it.
class BrowserSettingsModel final : public QObject {
    Q_OBJECT
    Q_PROPERTY(bool known READ known NOTIFY changed FINAL)
    Q_PROPERTY(QStringList sources READ sources NOTIFY changed FINAL)
    Q_PROPERTY(int sites READ sites NOTIFY changed FINAL)
    Q_PROPERTY(QString engine READ engine NOTIFY changed FINAL)
    Q_PROPERTY(int getting READ getting NOTIFY changed FINAL)
    Q_PROPERTY(QString work READ work NOTIFY changed FINAL)
    Q_PROPERTY(QVariantMap done READ done NOTIFY changed FINAL)
    Q_PROPERTY(QString problem READ problem NOTIFY changed FINAL)
    Q_PROPERTY(bool formPredictions READ formPredictions NOTIFY changed FINAL)
    Q_PROPERTY(bool crossSiteCookies READ crossSiteCookies NOTIFY changed FINAL)
    Q_PROPERTY(bool adblock READ adblock NOTIFY changed FINAL)
    Q_PROPERTY(QStringList excludedHosts READ excludedHosts NOTIFY changed FINAL)

public:
    explicit BrowserSettingsModel(CommandDispatcher& commands, QObject* parent = nullptr);

    [[nodiscard]] bool known() const { return m_known; }
    [[nodiscard]] QStringList sources() const { return m_sources; }
    [[nodiscard]] int sites() const { return m_sites; }
    [[nodiscard]] QString engine() const { return m_engine; }
    [[nodiscard]] int getting() const { return m_getting; }
    [[nodiscard]] QString work() const { return m_work; }
    [[nodiscard]] QVariantMap done() const { return m_done; }
    [[nodiscard]] QString problem() const { return m_problem; }
    [[nodiscard]] bool formPredictions() const { return m_formPredictions; }
    [[nodiscard]] bool crossSiteCookies() const { return m_crossSiteCookies; }
    [[nodiscard]] bool adblock() const { return m_adblock; }
    [[nodiscard]] QStringList excludedHosts() const { return m_excludedHosts; }
    Q_INVOKABLE void open();
    Q_INVOKABLE void refresh();
    Q_INVOKABLE void get();
    Q_INVOKABLE void copySignIns(const QString& source, const QString& domain, bool allSites);
    Q_INVOKABLE void forgetSignIns();
    Q_INVOKABLE void removeBrowsingData();
    Q_INVOKABLE void setPrivacy(bool formPredictions, bool crossSiteCookies, bool adblock, const QStringList& excludedHosts);

    void apply(const QJsonObject& event);
    void abandonPending(const QString& message);
    void reset();

signals:
    void changed();

private:
    CommandDispatcher& m_commands;
    bool m_known = false;
    QStringList m_sources;
    int m_sites = 0;
    QString m_engine;
    int m_getting = -1;
    bool m_formPredictions = false;
    bool m_crossSiteCookies = false;
    bool m_adblock = true;
    QStringList m_excludedHosts;
    std::optional<QString> m_checked;
    QString m_statusRequest;
    QString m_stepRequest;
    QString m_work;
    QVariantMap m_done;
    QString m_problem;

    void askStatus();
    void step(const QString& key, const QString& type, QJsonObject fields = {});
};
}
