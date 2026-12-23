#include "presentation/AgentLauncherModel.hpp"

#include <algorithm>
#include <cmath>
#include <limits>
#include <optional>
#include <tuple>
#include <utility>

#include <QDateTime>

using namespace Qt::StringLiterals;

namespace kodosi {
namespace {
struct TimeLeft {
    int days;
    int hours;
    int minutes;
};

std::optional<TimeLeft> timeLeft(const QVariantMap& limit, double now)
{
    constexpr qint64 minute = 60000;
    constexpr qint64 hour = 60 * minute;
    const auto resets = limit.value(u"resetsAtMs"_s);
    const auto left = resets.isNull() ? 0 : static_cast<qint64>(std::ceil(resets.toDouble() - now));
    if (left <= 0)
        return std::nullopt;
    const auto minutes = static_cast<int>((left + minute - 1) / minute);
    if (minutes >= 24 * 60) {
        const auto hours = static_cast<int>((left + hour - 1) / hour);
        return TimeLeft { hours / 24, hours % 24, 0 };
    }
    return TimeLeft { 0, minutes / 60, minutes % 60 };
}
}

QVariantMap AgentLauncherModel::describedLimit(QVariantMap limit)
{
    const auto scope = limit.value(u"scope"_s).toString();
    const auto minutes = limit.value(u"minutes"_s);
    const bool monthly = minutes.isNull();
    const auto duration = minutes.toInt();
    const int count = duration / 60;
    const bool partial = duration % 60 != 0;
    const bool days = count > 24 && count % 24 == 0;
    const auto period = monthly ? tr("month")
        : partial ? tr("%1m").arg(duration)
        : count == 24 ? tr("day")
        : count == 168 ? tr("week")
        : count % 24 == 0 ? tr("%1d").arg(count / 24)
                          : tr("%1h").arg(count);
    const auto window = scope.isEmpty() ? period : (monthly ? scope : scope + u" · "_s + period);
    const auto name = partial ? (scope.isEmpty() ? QString() : scope + u", "_s) + tr("%n minutes", "", duration)
        : scope.isEmpty()
        ? (monthly ? tr("This month")
                : count == 168 ? tr("This week")
                : days         ? tr("Last %n days", "", count / 24)
                               : tr("Last %n hours", "", count))
        : (monthly ? tr("%1, this month").arg(scope)
                : count == 168 ? tr("%1, this week").arg(scope)
                : days         ? tr("%1, last %n days", "", count / 24).arg(scope)
                               : tr("%1, last %n hours", "", count).arg(scope));
    limit.insert({ { u"id"_s, QString::number(duration) + u':' + scope }, { u"period"_s, period }, { u"window"_s, window },
        { u"spoken"_s, tr("%1: %2% used").arg(name, QString::number(limit.value(u"used"_s).toInt())) } });
    return limit;
}

QVariant AgentLauncherModel::nearestLimit(const QVariantList& limits, const QString& model)
{
    static const QStringList levels { u"normal"_s, u"near"_s, u"reached"_s };
    const auto nearness = [](const QVariant& limit) {
        const auto values = limit.toMap();
        return std::pair(levels.indexOf(values.value(u"level"_s).toString()), values.value(u"used"_s).toInt());
    };
    const auto now = QDateTime::currentMSecsSinceEpoch();
    QVariant nearest;
    for (const auto& limit : limits) {
        const auto values = limit.toMap();
        const auto reset = values.value(u"resetsAtMs"_s);
        const auto counted = values.value(u"model"_s).toString();
        if ((!reset.isNull() && reset.toLongLong() <= now) || (!model.isEmpty() && !counted.isEmpty() && counted != model))
            continue;
        if (!nearest.isValid() || nearness(limit) > nearness(nearest))
            nearest = limit;
    }
    return nearest;
}

QString AgentLauncherModel::accountTitle(const QString& name, const QString& program) const
{
    if (name == program)
        return tr("Default");
    const bool prefixed = name.size() > program.size() + 1 && name.startsWith(program)
        && (name.at(program.size()) == u'-' || name.at(program.size()) == u'_');
    const auto base = prefixed ? name.sliced(program.size() + 1) : name;
    return base.left(1).toUpper() + base.mid(1);
}

bool AgentLauncherModel::usageAvailable() const
{
    return std::ranges::any_of(m_agents, [](const QVariant& value) {
        const auto info = value.toMap();
        return info.value(u"installed"_s).toBool() && info.value(u"reportsUsage"_s).toBool()
            && !info.value(u"accounts"_s).toList().isEmpty();
    });
}

// Nothing to show yet, and something is on its way.
bool AgentLauncherModel::loadingUsage() const
{
    return !usageNearest().isValid() && std::ranges::any_of(m_agents, [](const QVariant& agent) {
        return std::ranges::any_of(agent.toMap().value(u"accounts"_s).toList(),
            [](const QVariant& account) { return account.toMap().value(u"usagePending"_s).toBool(); });
    });
}

// The accounts of each agent with a plan to show, or the first one while nobody is signed in.
QVariantList AgentLauncherModel::usageSections() const
{
    QVariantList sections;
    for (const auto& value : m_agents) {
        const auto info = value.toMap();
        if (!info.value(u"installed"_s).toBool() || !info.value(u"reportsUsage"_s).toBool())
            continue;
        const auto agent = info.value(u"agent"_s).toString();
        const auto accounts = info.value(u"accounts"_s).toList();
        const bool signedIn = std::ranges::any_of(accounts, [](const QVariant& entry) {
            const auto account = entry.toMap();
            return !account.value(u"identity"_s).toString().isEmpty() || !account.value(u"usage"_s).isNull();
        });
        QVariantList rows;
        QVariantList windows;
        QStringList seen;
        for (qsizetype place = 0; place < accounts.size(); ++place) {
            const auto account = accounts.at(place).toMap();
            const auto usage = account.value(u"usage"_s);
            const bool pending = account.value(u"usagePending"_s).toBool();
            if (signedIn ? usage.isNull() && !pending : place > 0)
                continue;
            for (const auto& limit : usage.toMap().value(u"limits"_s).toList()) {
                const auto id = limit.toMap().value(u"id"_s).toString();
                if (!seen.contains(id)) {
                    seen.append(id);
                    windows.append(limit);
                }
            }
            const auto name = account.value(u"name"_s).toString();
            const auto folder = account.value(u"folder"_s).toString();
            rows.append(QVariantMap { { u"name"_s, name },
                { u"title"_s, accountTitle(name, info.value(u"program"_s).toString()) },
                { u"key"_s, folder.isEmpty() ? account.value(u"command"_s) : folder },
                { u"identity"_s, account.value(u"identity"_s).toString() }, { u"usage"_s, usage }, { u"pending"_s, pending },
                { u"place"_s, place } });
        }
        std::ranges::sort(windows, {}, [](const QVariant& limit) {
            const auto values = limit.toMap();
            const auto minutes = values.value(u"minutes"_s);
            return std::tuple(minutes.isNull() ? std::numeric_limits<int>::max() : minutes.toInt(), values.value(u"scope"_s).toString());
        });
        if (!rows.isEmpty())
            sections.append(QVariantMap { { u"agent"_s, agent }, { u"rows"_s, rows }, { u"windows"_s, windows } });
    }
    return sections;
}

QVariant AgentLauncherModel::usageNearest() const
{
    QVariantList limits;
    for (const auto& section : usageSections()) {
        for (const auto& row : section.toMap().value(u"rows"_s).toList())
            limits.append(row.toMap().value(u"usage"_s).toMap().value(u"limits"_s).toList());
    }
    return nearestLimit(limits, {});
}

QVariant AgentLauncherModel::headline(const QVariantMap& usage, const QString& model) const
{
    return nearestLimit(usage.value(u"limits"_s).toList(), model);
}

QString AgentLauncherModel::resetIn(const QVariantMap& limit, double now) const
{
    const auto left = timeLeft(limit, now);
    if (!left)
        return {};
    if (left->days > 0)
        return left->hours == 0 ? tr("%1d", "time left").arg(left->days) : tr("%1d %2h").arg(left->days).arg(left->hours);
    if (left->hours > 0)
        return left->minutes == 0 ? tr("%1h", "time left").arg(left->hours) : tr("%1h %2m").arg(left->hours).arg(left->minutes);
    return tr("%1m").arg(left->minutes);
}

QString AgentLauncherModel::timeToReset(const QVariantMap& limit, double now) const
{
    const auto left = timeLeft(limit, now);
    if (!left)
        return {};
    QStringList parts;
    if (left->days > 0)
        parts.append(tr("%n days", "", left->days));
    if (left->hours > 0)
        parts.append(tr("%n hours", "", left->hours));
    if (left->minutes > 0)
        parts.append(tr("%n minutes", "", left->minutes));
    return parts.join(u' ');
}

QString AgentLauncherModel::spokenWithReset(const QVariantMap& limit, double now) const
{
    const auto spoken = limit.value(u"spoken"_s).toString();
    const auto left = timeToReset(limit, now);
    return left.isEmpty() ? spoken : tr("%1, resets in %2").arg(spoken, left);
}
}
