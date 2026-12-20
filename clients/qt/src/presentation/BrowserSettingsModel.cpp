#include "presentation/BrowserSettingsModel.hpp"
#include "runtime/RuntimeBridge.hpp"

#include <QJsonArray>
#include <QJsonDocument>
#include <QUuid>

#include <utility>

namespace kodosi {
BrowserSettingsModel::BrowserSettingsModel(CommandDispatcher& commands, QObject* parent)
    : QObject(parent)
    , m_commands(commands)
{
}

void BrowserSettingsModel::open()
{
    m_done.clear();
    m_problem.clear();
    emit changed();
    askStatus();
}

void BrowserSettingsModel::refresh()
{
    askStatus();
}

void BrowserSettingsModel::askStatus()
{
    m_statusRequest = QUuid::createUuidV7().toString(QUuid::WithoutBraces);
    const QJsonObject fields { { QStringLiteral("type"), QStringLiteral("browser.status") },
        { QStringLiteral("requestId"), m_statusRequest } };
    if (const auto sent = m_commands.send(QJsonDocument(fields).toJson(QJsonDocument::Compact)); !sent) {
        m_statusRequest.clear();
        m_problem = sent.error().message;
        emit changed();
    }
}

void BrowserSettingsModel::step(const QString& key, const QString& type, QJsonObject fields)
{
    if (!m_work.isEmpty())
        return;
    m_stepRequest = QUuid::createUuidV7().toString(QUuid::WithoutBraces);
    m_work = key;
    m_problem.clear();
    fields.insert(QStringLiteral("type"), type);
    fields.insert(QStringLiteral("requestId"), m_stepRequest);
    if (const auto sent = m_commands.send(QJsonDocument(fields).toJson(QJsonDocument::Compact)); !sent) {
        m_stepRequest.clear();
        m_work.clear();
        m_problem = sent.error().message;
    }
    emit changed();
}

void BrowserSettingsModel::get()
{
    if (!m_work.isEmpty())
        return;
    m_checked = m_engine;
    m_done.remove(QStringLiteral("engine"));
    step(QStringLiteral("engine"), QStringLiteral("browser.get"));
}

void BrowserSettingsModel::copySignIns(const QString& source, const QString& domain, bool allSites)
{
    if (!m_work.isEmpty() || (!allSites && domain.trimmed().isEmpty()))
        return;
    const auto scope = allSites ? QJsonValue(QStringLiteral("all")) : QJsonValue(QJsonObject { { QStringLiteral("site"), domain } });
    m_done.remove(source);
    step(source, QStringLiteral("browser.copy"), { { QStringLiteral("name"), source }, { QStringLiteral("scope"), scope } });
}

void BrowserSettingsModel::forgetSignIns()
{
    step(QStringLiteral("forget"), QStringLiteral("browser.forget"));
}

void BrowserSettingsModel::removeBrowsingData()
{
    step(QStringLiteral("clear"), QStringLiteral("browser.clear"));
}

void BrowserSettingsModel::setPrivacy(
    bool formPredictions, bool crossSiteCookies, bool adblock, const QStringList& excludedHosts)
{
    if (!m_work.isEmpty())
        return;
    m_formPredictions = formPredictions;
    m_crossSiteCookies = crossSiteCookies;
    m_adblock = adblock;
    m_excludedHosts = excludedHosts;
    QJsonArray excluded;
    for (const auto& host : excludedHosts)
        excluded.append(host);
    step(QStringLiteral("privacy"), QStringLiteral("browser.set"),
        { { QStringLiteral("formPredictions"), formPredictions },
            { QStringLiteral("crossSiteCookies"), crossSiteCookies },
            { QStringLiteral("adblock"), adblock },
            { QStringLiteral("excludedHosts"), excluded } });
}

void BrowserSettingsModel::apply(const QJsonObject& event)
{
    const auto request = event.value(QStringLiteral("requestId")).toString();
    if (request.isEmpty() || (request != m_statusRequest && request != m_stepRequest))
        return;
    const auto failed = event.value(QStringLiteral("type")).toString() == QStringLiteral("browser.error");
    if (failed)
        m_problem = event.value(QStringLiteral("message")).toString();
    if (request == m_statusRequest) {
        m_statusRequest.clear();
        if (!failed) {
            m_sources.clear();
            const auto sources = event.value(QStringLiteral("sources")).toArray();
            for (const auto& source : sources)
                m_sources.append(source.toObject().value(QStringLiteral("name")).toString());
            m_sites = event.value(QStringLiteral("sites")).toInt();
            m_engine = event.value(QStringLiteral("engine")).toString();
            const auto getting = event.value(QStringLiteral("getting"));
            m_getting = getting.isDouble() ? getting.toInt() : -1;
            m_formPredictions = event.value(QStringLiteral("formPredictions")).toBool();
            m_crossSiteCookies = event.value(QStringLiteral("crossSiteCookies")).toBool();
            m_adblock = event.value(QStringLiteral("adblock")).toBool(true);
            m_excludedHosts.clear();
            const auto excluded = event.value(QStringLiteral("excludedHosts")).toArray();
            for (const auto& host : excluded)
                m_excludedHosts.append(host.toString());
            m_known = true;
            if (m_checked && m_work.isEmpty()) {
                if (!m_checked->isEmpty() && *m_checked == m_engine)
                    m_done.insert(QStringLiteral("engine"), tr("Up to date"));
                m_checked.reset();
            }
        }
        emit changed();
        return;
    }
    m_stepRequest.clear();
    const auto key = std::exchange(m_work, {});
    const auto operation = event.value(QStringLiteral("operation")).toString();
    if (failed)
        m_checked.reset();
    if (!failed && operation == QStringLiteral("browser.copy")) {
        m_done.insert(key, tr("Copied for %n sites", nullptr, event.value(QStringLiteral("sites")).toInt()));
    } else if (!failed && operation != QStringLiteral("browser.get")) {
        m_done.clear();
        if (operation == QStringLiteral("browser.clear"))
            m_done.insert(key, tr("Removed"));
    }
    emit changed();
    askStatus();
}

void BrowserSettingsModel::abandonPending(const QString& message)
{
    for (const auto& id : { m_statusRequest, m_stepRequest }) {
        if (!id.isEmpty())
            apply({ { QStringLiteral("type"), QStringLiteral("browser.error") }, { QStringLiteral("requestId"), id },
                { QStringLiteral("message"), message } });
    }
}

void BrowserSettingsModel::reset()
{
    m_checked.reset();
    m_statusRequest.clear();
    m_stepRequest.clear();
    m_work.clear();
    emit changed();
}
}
