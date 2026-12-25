#include "presentation/chat/ChatDock.hpp"
#include "presentation/launcher/AgentLauncherModel.hpp"
#include "presentation/chat/ChatPage.hpp"
#include "presentation/chat/ChatProse.hpp"
#include "presentation/chat/ChatSnapshot.hpp"
#include "presentation/chat/ChatWords.hpp"

#include <QLocale>

using namespace Qt::StringLiterals;

namespace kodosi::dock {
using namespace chat;
namespace {

/// One line more than the card shows, so that it knows when there are more.
constexpr qsizetype mostAskLines = 15;

QVariantMap permission(const QJsonObject& values)
{
    const auto tool = values.value(u"tool"_s).toObject();
    const auto name = text(tool, "name");
    const auto target = text(tool, "target");
    const auto detail = detailOf(tool);
    const auto always = values.value(u"always"_s).toObject();
    const bool rule = text(always, "kind") == "rule"_L1;
    QVariantList lines;
    for (const auto& file : detail.value(u"files"_s).toArray())
        lines += chatLines(file.toObject().value(u"lines"_s).toArray(), mostAskLines - lines.size());
    return { { u"icon"_s, ChatWords::icon(text(tool, "kind")) }, { u"name"_s, name }, { u"title"_s, target.isEmpty() ? name : target },
        { u"command"_s, text(detail, "command") }, { u"lines"_s, lines },
        { u"always"_s, rule ? text(always, "text") : ChatWords::mode(text(always, "mode")) }, { u"alwaysCode"_s, rule },
        { u"sessionOnly"_s, always.value(u"session"_s).toBool() }, { u"helper"_s, text(values, "helper") },
        { u"reason"_s, text(values, "reason") } };
}

QVariantMap questions(const QJsonObject& values)
{
    QVariantList questions;
    QStringList topics;
    for (const auto& value : values.value(u"questions"_s).toArray()) {
        const auto question = value.toObject();
        if (const auto topic = text(question, "header"); !topic.isEmpty())
            topics.append(topic);
        questions.append(QVariantMap { { u"question"_s, text(question, "question") }, { u"multiple"_s, question.value(u"multiple"_s).toBool() },
            { u"optional"_s, question.value(u"optional"_s).toBool() },
            { u"options"_s, entries(question.value(u"options"_s).toArray(), { { u"description"_s, QString {} } }) } });
    }
    const auto only = questions.size() == 1 ? questions.first().toMap() : QVariantMap {};
    return { { u"questions"_s, questions }, { u"topics"_s, topics.join(u" · "_s) },
        { u"direct"_s, !only.isEmpty() && !only.value(u"optional"_s).toBool() && !only.value(u"multiple"_s).toBool() } };
}

}

QVariantMap ask(const QJsonObject& ask, ChatTranscript& thread)
{
    const auto values = body(ask);
    const auto id = text(ask, "id");
    const auto kind = kindOf(ask);
    QVariantMap shown { { u"id"_s, id }, { u"kind"_s, kind } };
    if (kind == "permission"_L1) {
        shown.insert(permission(values));
    } else if (kind == "question"_L1) {
        shown.insert(questions(values));
    } else if (kind == "plan"_L1) {
        QVariantList choices;
        for (const auto& value : values.value(u"choices"_s).toArray()) {
            const auto choice = value.toString();
            choices.append(QVariantMap { { u"choice"_s, choice }, { u"label"_s, ChatWords::approval(choice) } });
        }
        shown.insert({ { u"blocks"_s, thread.show(id + u".ask"_s, text(values, "text"))->values() }, { u"choices"_s, choices } });
    }
    return shown;
}

QVariantMap facts(const QJsonObject& facts)
{
    const auto mode = text(facts, "mode");
    const auto limits = facts.value(u"limits"_s).toArray().toVariantList();
    const auto cost = facts.value(u"cost"_s).toDouble();
    QVariantMap shown { { u"agent"_s, text(facts, "agent") }, { u"model"_s, text(facts, "model") },
        { u"modelName"_s, text(facts, "modelName") }, { u"effort"_s, text(facts, "effort") },
        { u"background"_s, facts.value(u"background"_s).toInt() }, { u"mode"_s, mode }, { u"modeLabel"_s, ChatWords::mode(mode) },
        { u"modeIcon"_s, ChatWords::modeIcon(mode) }, { u"limits"_s, limits }, { u"limit"_s, AgentLauncherModel::nearestLimit(limits, {}) },
        { u"cost"_s, cost > 0 ? ChatWords::cost(cost) : QString {} } };
    if (const auto context = facts.value(u"context"_s).toObject(); !context.isEmpty()) {
        shown.insert({ { u"context"_s, context.value(u"used"_s).toInt() }, { u"contextLevel"_s, text(context, "level") },
            { u"tokens"_s, ChatWords::tokens(context.value(u"tokens"_s).toInteger(), context.value(u"window"_s).toInteger()) } });
    }
    if (const auto credits = facts.value(u"credits"_s).toObject(); !credits.isEmpty()) {
        QVariantMap spent { { u"spent"_s, ChatWords::credits(credits.value(u"used"_s).toDouble()) } };
        if (const auto limit = credits.value(u"limit"_s); limit.isDouble()) {
            spent.insert({ { u"limit"_s, ChatWords::credits(limit.toDouble()) }, { u"used"_s, credits.value(u"share"_s).toInt() },
                { u"level"_s, text(credits, "level") } });
        }
        shown.insert(u"credits"_s, spent);
    }
    return shown;
}

QVariantList entries(const QJsonArray& list, const QVariantMap& empty)
{
    QVariantList entries;
    for (const auto& value : list) {
        auto entry = empty;
        entry.insert(value.toObject().toVariantMap());
        entries.append(entry);
    }
    return entries;
}

}
