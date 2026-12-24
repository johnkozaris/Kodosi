#include "presentation/settings/BrowserSettingsModel.hpp"
#include "runtime/CommandSink.hpp"

#include <utility>

using namespace Qt::StringLiterals;

namespace kodosi {
BrowserSettingsModel::BrowserSettingsModel(CommandSink& commands, QObject* parent)
    : QObject(parent)
    , m_commands(commands)
{
}

void BrowserSettingsModel::open()
{
    m_done.clear();
    m_problem.clear();
    emit changed();
    refresh();
}

void BrowserSettingsModel::refresh()
{
    if (m_commands.asks(this, "browser.status"_L1))
        return;
    m_commands.ask("browser.status"_L1, {}, this, [this](const CommandSink::Answer& answer) {
        if (answer) {
            m_status = answer->toVariantMap();
            if (const auto before = std::exchange(m_checked, {}); !before.isEmpty() && before == m_status.value(u"engine"_s))
                m_done.insert(u"engine"_s, tr("Up to date"));
        } else {
            m_problem = answer.error().message;
        }
        emit changed();
    });
}

void BrowserSettingsModel::step(
    const QString& key, QLatin1StringView type, QJsonObject fields, std::function<void(const QJsonObject&)> done)
{
    if (!m_work.isEmpty())
        return;
    m_work = key;
    m_done.remove(key);
    m_problem.clear();
    emit changed();
    m_commands.ask(type, std::move(fields), this, [this, done = std::move(done)](const CommandSink::Answer& answer) {
        m_work.clear();
        if (answer)
            done(*answer);
        else
            m_problem = answer.error().message;
        emit changed();
        // A status from before this step says nothing about it.
        m_commands.forget(this, "browser.status"_L1);
        refresh();
    });
}

void BrowserSettingsModel::get()
{
    step(u"engine"_s, "browser.get"_L1, {},
        [this, before = m_status.value(u"engine"_s).toString()](const QJsonObject&) { m_checked = before; });
}

void BrowserSettingsModel::copySignIns(const QString& source, const QString& domain, bool allSites)
{
    if (!allSites && domain.trimmed().isEmpty())
        return;
    const auto scope = allSites ? QJsonValue(u"all"_s) : QJsonValue(QJsonObject { { u"site"_s, domain } });
    step(source, "browser.copy"_L1, { { u"name"_s, source }, { u"scope"_s, scope } }, [this, source](const QJsonObject& answer) {
        m_done.insert(source, tr("Copied for %n sites", nullptr, answer["sites"_L1].toInt()));
    });
}

void BrowserSettingsModel::forgetSignIns()
{
    step(u"forget"_s, "browser.forget"_L1, {}, [this](const QJsonObject&) { m_done.clear(); });
}

void BrowserSettingsModel::removeBrowsingData()
{
    step(u"clear"_s, "browser.clear"_L1, {}, [this](const QJsonObject&) { m_done = { { u"clear"_s, tr("Removed") } }; });
}

void BrowserSettingsModel::choose(const QVariantMap& choices)
{
    if (!m_work.isEmpty())
        return;
    m_status.insert(choices);
    QJsonObject fields;
    for (const auto& choice : { u"formPredictions"_s, u"crossSiteCookies"_s, u"adblock"_s, u"excludedHosts"_s })
        fields.insert(choice, QJsonValue::fromVariant(m_status.value(choice)));
    step(u"privacy"_s, "browser.set"_L1, fields, [this](const QJsonObject&) { m_done.clear(); });
}
}
