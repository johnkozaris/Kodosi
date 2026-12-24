#include "presentation/agents/Agents.hpp"

#include <QMap>

#include <algorithm>

using namespace Qt::StringLiterals;

namespace kodosi {
namespace {

const QMap<QString, QString> labels { { u"claude"_s, u"Claude Code"_s }, { u"codex"_s, u"Codex"_s }, { u"copilot"_s, u"Copilot CLI"_s },
    { u"cursor"_s, u"Cursor"_s }, { u"opencode"_s, u"OpenCode"_s }, { u"antigravity"_s, u"Antigravity CLI"_s } };

}

bool Agents::knows(const QString& program)
{
    return labels.contains(program);
}

QString Agents::kind(const QString& program)
{
    return knows(program) ? program : u"shell"_s;
}

QString Agents::kindNamed(const QString& name)
{
    const auto kinds = labels.keys();
    const auto named = std::ranges::find_if(kinds, [&](const QString& kind) { return name.contains(kind, Qt::CaseInsensitive); });
    return named == kinds.end() ? u"shell"_s : *named;
}

QString Agents::label(const QString& kind)
{
    return labels.value(kind, tr("Shell"));
}

QString Agents::effort(const QString& id)
{
    static const QMap<QString, const char*> names { { u"none"_s, QT_TR_NOOP("None") }, { u"minimal"_s, QT_TR_NOOP("Minimal") },
        { u"low"_s, QT_TR_NOOP("Low") }, { u"medium"_s, QT_TR_NOOP("Medium") }, { u"high"_s, QT_TR_NOOP("High") },
        { u"xhigh"_s, QT_TR_NOOP("Extra high") }, { u"max"_s, QT_TR_NOOP("Max") } };
    const auto* name = names.value(id);
    return name ? tr(name) : id.left(1).toUpper() + id.mid(1);
}

QString Agents::opening(bool ownChat, bool chat)
{
    if (ownChat)
        return chat ? tr("Works in the chat, in a separate conversation.") : tr("Its own app runs in the terminal.");
    return chat ? tr("You can switch to the terminal at any time.") : tr("You can switch to the chat at any time.");
}

}
