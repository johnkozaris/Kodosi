#include "presentation/AgentLauncherModel.hpp"

#include <algorithm>
#include <utility>

#include <QDateTime>
#include <QJsonArray>

using namespace Qt::StringLiterals;

namespace kodosi {
namespace {
constexpr qint64 RefreshMilliseconds = 8000;

QString field(const QVariant& entry, const QString& key)
{
    return entry.toMap().value(key).toString();
}

auto named(const QVariantList& entries, const QString& key, const QString& value)
{
    return std::ranges::find_if(entries, [&](const QVariant& entry) { return field(entry, key) == value; });
}

/// The value as long as the list has an entry with this id.
QString listed(const QString& value, const QVariantList& entries)
{
    return named(entries, u"id"_s, value) == entries.end() ? QString {} : value;
}

bool installed(const QVariant& info)
{
    return info.toMap().value(u"installed"_s).toBool();
}

QVariantMap usageSources(const QVariantList& agents)
{
    QVariantMap sources;
    for (const auto& value : agents) {
        const auto info = value.toMap();
        if (!installed(info) || !info.value(u"reportsUsage"_s).toBool())
            continue;
        for (const auto& account : info.value(u"accounts"_s).toList())
            sources.insert(field(info, u"agent"_s) + u'/' + field(account, u"name"_s), account);
    }
    return sources;
}

QVariant nullable(const QString& value)
{
    return value.isEmpty() ? QVariant::fromValue(nullptr) : QVariant(value);
}
}

AgentLauncherModel::AgentLauncherModel(CommandSink& commands, QObject* parent, QString computer)
    : QObject(parent)
    , m_commands(commands)
    , m_computer(std::move(computer))
{
    for (const auto signal : { &AgentLauncherModel::agentsChanged, &AgentLauncherModel::modelsChanged,
             &AgentLauncherModel::choiceChanged })
        connect(this, signal, this, &AgentLauncherModel::plansChanged);
    connect(this, &AgentLauncherModel::agentsChanged, this, &AgentLauncherModel::usageChanged);
    connect(this, &AgentLauncherModel::agentsChanged, this, &AgentLauncherModel::updatesChanged);
    connect(this, &AgentLauncherModel::tasksChanged, this, &AgentLauncherModel::updatesChanged);
}

AgentLauncherModel* AgentLauncherModel::of(const QString& computer)
{
    if (computer.isEmpty() || computer == m_computer)
        return this;
    auto*& known = m_computers[computer];
    if (!known) {
        known = new AgentLauncherModel(m_commands, this, computer);
        known->refresh(true);
    }
    return known;
}

QString AgentLauncherModel::ask(QLatin1StringView type, QJsonObject fields, CommandSink::Answered answered)
{
    if (!m_computer.isEmpty())
        fields.insert("computer"_L1, m_computer);
    return m_commands.ask(type, std::move(fields), this, std::move(answered));
}

void AgentLauncherModel::refresh(bool force)
{
    if (m_commands.asks(this, "provider.agents"_L1)) {
        m_refreshesAgain = m_refreshesAgain || force;
        return;
    }
    if (!force && QDateTime::currentMSecsSinceEpoch() - m_refreshedAt < RefreshMilliseconds)
        return;
    ask("provider.agents"_L1, {}, [this, asOf = m_changes](const CommandSink::Answer& answer) {
        if (answer) {
            m_refreshedAt = QDateTime::currentMSecsSinceEpoch();
            const auto result = answer->value("result"_L1).toObject();
            adopt(result["choice"_L1].toObject(), asOf);
            adoptAgents(result["agents"_L1].toArray().toVariantList());
        }
        if (std::exchange(m_refreshesAgain, false))
            refresh(true);
    });
}

void AgentLauncherModel::adoptAgents(QVariantList agents)
{
    if (agents == m_agents)
        return;
    const auto before = usageSources(m_agents);
    const auto after = usageSources(agents);
    if (before != after) {
        m_commands.forget(this, "provider.usage"_L1);
        m_usage.removeIf([&](const auto& entry) {
            return !after.contains(entry.key()) || after.value(entry.key()) != before.value(entry.key());
        });
        m_usageRead = false;
    }
    m_agents = std::move(agents);
    m_models.removeIf([this](const auto& entry) {
        const auto info = named(m_agents, u"agent"_s, entry.key());
        return info == m_agents.cend() || !installed(*info);
    });
    emit agentsChanged();
    emit modelsChanged();
    if (before != after)
        emit usageSourcesChanged();
}

void AgentLauncherModel::loadModels(const QString& agent, bool ask)
{
    if (agent.isEmpty() || m_models.contains(agent))
        return;
    if (m_loadingModels.contains(agent)) {
        if (ask)
            m_asksForModels.insert(agent);
        return;
    }
    if (const auto info = named(m_agents, u"agent"_s, agent); info == m_agents.cend() || !installed(*info))
        return;
    m_loadingModels.append(agent);
    emit modelsChanged();
    this->ask("provider.agentModels"_L1, { { u"agent"_s, agent }, { u"ask"_s, ask } },
        [this, agent, ask, asOf = m_changes](const CommandSink::Answer& answer) {
            m_loadingModels.removeAll(agent);
            if (answer) {
                const auto result = answer->value("result"_L1).toObject();
                if (result["listed"_L1].toBool())
                    m_models.insert(agent,
                        QVariantMap { { u"models"_s, result["models"_L1].toArray().toVariantList() },
                            { u"efforts"_s, result["efforts"_L1].toArray().toVariantList() } });
                adopt(result["choice"_L1].toObject(), asOf);
            }
            if (m_asksForModels.remove(agent) && !ask)
                loadModels(agent, true);
            emit modelsChanged();
        });
}

QVariantMap AgentLauncherModel::plans() const
{
    QVariantMap plans;
    for (const auto& info : m_agents)
        plans.insert(field(info, u"agent"_s), plan(info.toMap()));
    return plans;
}

// What the person saved, as far as the agent still offers it.
QVariantMap AgentLauncherModel::plan(const QVariantMap& info) const
{
    const auto agent = field(info, u"agent"_s);
    const auto picks = m_choice.value(u"picks"_s).toList();
    const auto picked = named(picks, u"agent"_s, agent);
    const auto saved = picked == picks.end() ? QVariantMap() : picked->toMap();
    const auto accounts = info.value(u"accounts"_s).toList();
    const auto chosen = named(accounts, u"name"_s, field(saved, u"account"_s));
    const auto account = chosen == accounts.end() ? accounts.value(0) : *chosen;
    const bool known = m_models.contains(agent);
    const auto kept = [&](const QString& value, const QVariantList& offered) { return known ? listed(value, offered) : value; };
    const auto offer = m_models.value(agent).toMap();
    const auto models = offer.value(u"models"_s).toList();
    const auto modelId = kept(field(saved, u"model"_s), models);
    const auto model = named(models, u"id"_s, modelId);
    const auto efforts = AgentLauncherModel::efforts(offer, modelId);
    const auto effortId = kept(field(saved, u"effort"_s), efforts);
    const auto contexts = model == models.end() ? QVariantList() : model->toMap().value(u"contexts"_s).toList();
    const auto contextId = kept(field(saved, u"context"_s), contexts);
    const auto offered = [&](const QString& kind, const QString& all, const QString& usual) {
        const auto value = field(saved, kind);
        return info.value(all).toStringList().contains(value) ? value : field(info, usual);
    };
    const auto permissions = offered(u"permissions"_s, u"permissions"_s, u"defaultPermissions"_s);
    const auto output = offered(u"output"_s, u"outputs"_s, u"defaultOutput"_s);
    const auto outputs = info.value(u"outputs"_s).toStringList();
    const bool fast = info.value(u"fast"_s).toBool() && saved.value(u"fast"_s).toBool();
    const bool chat = info.value(u"chat"_s).toBool() && saved.value(u"chat"_s, true).toBool();
    QVariant start;
    if (installed(info) && account.isValid()) {
        QVariantMap starting { { u"agent"_s, agent }, { u"account"_s, field(account, u"name"_s) }, { u"model"_s, modelId },
            { u"effort"_s, effortId }, { u"context"_s, contextId }, { u"permissions"_s, permissions }, { u"fast"_s, fast } };
        if (info.value(u"chat"_s).toBool())
            starting.insert(u"chat"_s, chat);
        if (!outputs.isEmpty())
            starting.insert(u"output"_s, output);
        start = starting;
    }
    return { { u"account"_s, account }, { u"modelId"_s, modelId }, { u"model"_s, model == models.end() ? QVariant() : *model },
        { u"efforts"_s, efforts }, { u"effortId"_s, effortId }, { u"contexts"_s, contexts }, { u"contextId"_s, contextId },
        { u"permissions"_s, permissions }, { u"output"_s, output },
        { u"outputs"_s, chat && info.value(u"ownChat"_s).toBool() ? QStringList() : outputs }, { u"fast"_s, fast },
        { u"chat"_s, chat }, { u"start"_s, start } };
}

QVariantList AgentLauncherModel::efforts(const QVariantMap& offer, const QString& modelId)
{
    const auto models = offer.value(u"models"_s).toList();
    auto efforts = offer.value(u"efforts"_s).toList();
    if (const auto model = named(models, u"id"_s, modelId); model != models.end()) {
        const auto allowed = model->toMap().value(u"efforts"_s).toStringList();
        efforts.removeIf([&allowed](const QVariant& effort) { return !allowed.contains(field(effort, u"id"_s)); });
    }
    return efforts;
}

bool AgentLauncherModel::addingAccount() const
{
    return m_commands.asks(this, "provider.addAccount"_L1);
}

void AgentLauncherModel::addAccount(const QString& agent, const QString& name)
{
    if (addingAccount() || name.trimmed().isEmpty())
        return;
    m_accountError.clear();
    ask("provider.addAccount"_L1, { { u"agent"_s, agent }, { u"name"_s, name.trimmed() } },
        [this, agent](const CommandSink::Answer& answer) {
            if (answer) {
                const auto account = answer->value("result"_L1).toObject().toVariantMap();
                for (auto& value : m_agents) {
                    if (field(value, u"agent"_s) != agent)
                        continue;
                    auto info = value.toMap();
                    info.insert(u"accounts"_s, info.value(u"accounts"_s).toList() << account);
                    value = info;
                    emit agentsChanged();
                }
                const auto name = field(account, u"name"_s);
                choose(u"account"_s, agent, name);
                emit accountAdded(agent, name);
                refresh(true);
            } else {
                m_accountError = answer.error().message;
            }
            emit accountErrorChanged();
        });
    emit accountErrorChanged();
}

void AgentLauncherModel::chooseAgent(const QString& agent)
{
    m_choice.insert(u"agent"_s, nullable(agent));
    emit choiceChanged();
    change({ { u"type"_s, u"tab"_s }, { u"agent"_s, QJsonValue::fromVariant(nullable(agent)) } });
}

void AgentLauncherModel::choose(const QString& kind, const QString& agent, const QVariant& value)
{
    const auto info = named(m_agents, u"agent"_s, agent);
    if (info == m_agents.cend())
        return;
    const auto shown = plan(info->toMap());
    QVariantMap pick { { u"agent"_s, agent }, { u"account"_s, nullable(field(shown.value(u"account"_s), u"name"_s)) },
        { u"model"_s, nullable(field(shown, u"modelId"_s)) }, { u"effort"_s, nullable(field(shown, u"effortId"_s)) },
        { u"context"_s, nullable(field(shown, u"contextId"_s)) }, { u"permissions"_s, shown.value(u"permissions"_s) },
        { u"output"_s, shown.value(u"output"_s) }, { u"fast"_s, shown.value(u"fast"_s) }, { u"chat"_s, shown.value(u"chat"_s) } };
    if (!pick.contains(kind))
        return;
    pick.insert(kind, value.typeId() == QMetaType::Bool ? value : nullable(value.toString()));
    auto picks = m_choice.value(u"picks"_s).toList();
    picks.removeIf([&agent](const QVariant& entry) { return field(entry, u"agent"_s) == agent; });
    picks.append(pick);
    m_choice.insert(u"picks"_s, picks);
    emit choiceChanged();
    pick.insert(u"type"_s, u"pick"_s);
    change(QJsonObject::fromVariantMap(pick));
}

void AgentLauncherModel::change(const QJsonObject& change)
{
    ++m_changes;
    ask("provider.choose"_L1, { { u"change"_s, change } }, [this, asOf = m_changes](const CommandSink::Answer& answer) {
        if (answer)
            adopt(answer->value("result"_L1).toObject(), asOf);
    });
}

void AgentLauncherModel::adopt(const QJsonObject& choice, int asOf)
{
    auto chosen = choice.toVariantMap();
    if (asOf != m_changes || chosen == m_choice)
        return;
    m_choice = std::move(chosen);
    emit choiceChanged();
}

void AgentLauncherModel::listFolders(const QString& path, bool browse)
{
    if (!browse && (m_openingFolder || !m_listing.isEmpty()))
        return;
    m_commands.forget(this, "folders.list"_L1);
    if (browse) {
        m_openingFolder = true;
        m_folderError.clear();
        emit foldersChanged();
    }
    QJsonObject fields;
    if (!path.isEmpty())
        fields.insert("path"_L1, path);
    ask("folders.list"_L1, fields, [this, path, browse](const CommandSink::Answer& answer) {
        m_openingFolder = false;
        const auto folders = answer ? answer->value("folders"_L1).toObject().toVariantMap() : QVariantMap {};
        if (answer && !browse && m_folderError.isEmpty() && m_places == folders)
            return;
        m_folderError = answer ? QString {} : answer.error().message;
        if (answer && path.isEmpty())
            m_places = folders;
        if (answer && browse)
            m_listing = folders;
        emit foldersChanged();
    });
}

void AgentLauncherModel::closeFolders()
{
    if (std::exchange(m_openingFolder, false))
        m_commands.forget(this, "folders.list"_L1);
    m_listing.clear();
    m_folderError.clear();
    emit foldersChanged();
}

void AgentLauncherModel::reset()
{
    for (auto* other : std::exchange(m_computers, {}))
        other->deleteLater();
    m_places.clear();
    closeFolders();
    m_updates.clear();
    m_updatesChecked = false;
    m_serverTasks.clear();
    m_localTaskErrors.clear();
    m_tasksRevision = -1;
    rebuildTasks();
    emit updatesChanged();
}
}
