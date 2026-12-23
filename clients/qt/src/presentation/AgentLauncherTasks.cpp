#include "presentation/AgentLauncherModel.hpp"

#include <algorithm>
#include <utility>

#include <QJsonArray>
#include <QTimer>

using namespace Qt::StringLiterals;

namespace kodosi {
namespace {
QVariantMap byAgent(const QJsonArray& entries)
{
    QVariantMap map;
    for (const auto& entry : entries)
        map.insert(entry["agent"_L1].toString(), entry.toObject().toVariantMap());
    return map;
}

QString statusOf(const QVariant& task)
{
    return task.toMap().value(u"status"_s).toString();
}
}

bool AgentLauncherModel::checkingUpdates() const
{
    return m_commands.asks(this, "provider.agentUpdates"_L1);
}

QVariantList AgentLauncherModel::updatableAgents() const
{
    auto agents = m_agents;
    agents.removeIf([this](const QVariant& value) {
        const auto info = value.toMap();
        const auto agent = info.value(u"agent"_s).toString();
        const auto update = m_updates.value(agent).toMap();
        return !info.value(u"installed"_s).toBool() || statusOf(m_tasks.value(agent)) == "running"_L1
            || !update.value(u"updateAvailable"_s).toBool() || !update.value(u"canUpdate"_s).toBool();
    });
    return agents;
}

void AgentLauncherModel::checkUpdates(bool force)
{
    if (checkingUpdates()) {
        m_checksUpdatesAgain = true;
        m_checksUpdatesForce = m_checksUpdatesForce || force;
        return;
    }
    ask("provider.agentUpdates"_L1, { { u"force"_s, force } }, [this, force](const CommandSink::Answer& answer) {
        if (answer) {
            m_updates = byAgent(answer->value("result"_L1).toObject()["agents"_L1].toArray());
            m_updatesChecked = true;
            if (force)
                refresh(true);
        }
        emit updatesChanged();
        if (std::exchange(m_checksUpdatesAgain, false))
            checkUpdates(std::exchange(m_checksUpdatesForce, false));
    });
    emit updatesChanged();
}

void AgentLauncherModel::installAgent(const QString& agent)
{
    start(u"install"_s, "provider.installAgent"_L1, agent);
}

void AgentLauncherModel::updateAgent(const QString& agent)
{
    start(u"update"_s, "provider.updateAgent"_L1, agent);
}

void AgentLauncherModel::updateAllAgents()
{
    for (const auto& info : updatableAgents())
        updateAgent(info.toMap().value(u"agent"_s).toString());
}

void AgentLauncherModel::start(const QString& kind, QLatin1StringView type, const QString& agent)
{
    m_localTaskErrors.remove(agent);
    rebuildTasks();
    ask(type, { { u"agent"_s, agent } }, [this, kind, agent, asOf = m_tasksRevision](const CommandSink::Answer& answer) {
        if (!answer) {
            m_localTaskErrors.insert(agent, QVariantMap { { u"agent"_s, agent }, { u"kind"_s, kind },
                { u"status"_s, u"failed"_s }, { u"message"_s, answer.error().message } });
            rebuildTasks();
        } else if (adoptTasks(*answer, asOf)) {
            refresh(true);
            checkUpdates(true);
        }
    });
}

void AgentLauncherModel::watchTasks(bool active)
{
    if (std::exchange(m_watchingTasks, active) != active)
        pollTasks(true);
}

void AgentLauncherModel::resumeWatching()
{
    for (auto* other : std::as_const(m_computers))
        other->resumeWatching();
    if (m_watchingTasks) {
        pollTasks(true);
        checkUpdates();
    }
}

// The runtime answers a poll that names a revision when there is a newer one.
void AgentLauncherModel::pollTasks(bool initial)
{
    if (!m_watchingTasks || m_commands.asks(this, "provider.agentTasks"_L1))
        return;
    QJsonObject fields;
    if (!initial && m_tasksRevision >= 0)
        fields.insert("after"_L1, m_tasksRevision);
    ask("provider.agentTasks"_L1, fields, [this, asOf = m_tasksRevision](const CommandSink::Answer& answer) {
        if (answer) {
            if (adoptTasks(*answer, asOf)) {
                refresh(true);
                checkUpdates(true);
            }
            pollTasks(false);
        } else if (!answer.error().quiet()) {
            QTimer::singleShot(2000, this, [this] { pollTasks(true); });
        }
    });
}

bool AgentLauncherModel::adoptTasks(const QJsonObject& answer, qint64 requestedAt)
{
    const auto result = answer["result"_L1].toObject();
    const auto revision = result["revision"_L1].toInteger(-1);
    if (requestedAt != m_tasksRevision && (revision < m_tasksRevision || requestedAt > m_tasksRevision))
        return false;
    if (revision >= 0)
        m_tasksRevision = revision;
    auto next = byAgent(result["tasks"_L1].toArray());
    if (next == m_serverTasks)
        return false;
    const auto before = std::exchange(m_serverTasks, std::move(next));
    m_localTaskErrors.removeIf([&](const auto& error) {
        const auto known = m_serverTasks.value(error.key());
        return known.isValid() && known != before.value(error.key());
    });
    rebuildTasks();
    return std::ranges::any_of(before.keys(), [&](const QString& agent) {
        return statusOf(before.value(agent)) == "running"_L1 && statusOf(m_serverTasks.value(agent)) == "done"_L1;
    });
}

void AgentLauncherModel::rebuildTasks()
{
    auto merged = m_serverTasks;
    for (const auto& [agent, error] : m_localTaskErrors.asKeyValueRange()) {
        if (statusOf(merged.value(agent)) != "running"_L1)
            merged.insert(agent, error);
    }
    if (merged != m_tasks) {
        m_tasks = std::move(merged);
        emit tasksChanged();
    }
}
}
