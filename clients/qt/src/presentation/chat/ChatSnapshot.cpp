#include "presentation/chat/ChatSnapshot.hpp"

#include <QSet>

#include <algorithm>
#include <array>
#include <utility>

using namespace Qt::StringLiterals;

namespace kodosi {
using namespace chat;
namespace {

/// The lists that an update replaces as a whole.
constexpr std::array lists {
    std::pair { "asks"_L1, &ChatSnapshot::asks },
    std::pair { "queued"_L1, &ChatSnapshot::queued },
    std::pair { "tasks"_L1, &ChatSnapshot::tasks },
    std::pair { "helpers"_L1, &ChatSnapshot::helpers },
    std::pair { "commands"_L1, &ChatSnapshot::commands },
    std::pair { "settings"_L1, &ChatSnapshot::settings },
    std::pair { "peers"_L1, &ChatSnapshot::peers },
};

bool knownItem(const QJsonValue& value)
{
    static const QSet<QString> kinds { u"person"_s, u"text"_s, u"tool"_s, u"pictures"_s, u"turn"_s, u"note"_s, u"reasoning"_s,
        u"canvasFile"_s, u"sources"_s };
    const auto item = value.toObject();
    return item.value(u"id"_s).isString() && item.value(u"at"_s).isDouble() && kinds.contains(kindOf(item));
}

bool knownState(const QJsonValue& value)
{
    static const QSet<QString> states { u"away"_s, u"idle"_s, u"working"_s, u"asking"_s };
    return states.contains(value.toString());
}

}

std::optional<ChatSnapshot> ChatSnapshot::read(const QJsonObject& value)
{
    ChatSnapshot chat;
    chat.destination = text(value, "destination");
    chat.revision = value.value(u"revision"_s).toInteger(-1);
    chat.state = text(value, "state");
    chat.now = value.value(u"now"_s).toObject();
    chat.facts = value.value(u"facts"_s).toObject();
    chat.rows = value.value(u"rows"_s).toArray();
    const auto items = value.value(u"items"_s);
    if (chat.destination.isEmpty() || chat.revision < 0 || !knownState(chat.state) || !value.value(u"facts"_s).isObject() || !items.isArray())
        return std::nullopt;
    for (const auto& item : items.toArray()) {
        if (!knownItem(item))
            return std::nullopt;
        chat.items.append(item.toObject());
    }
    for (const auto& [name, list] : lists)
        chat.*list = value.value(name).toArray();
    return chat;
}

QJsonObject* ChatSnapshot::lastItem(const QString& id)
{
    const auto item = std::find_if(items.rbegin(), items.rend(), [&id](const QJsonObject& known) { return text(known, "id") == id; });
    return item == items.rend() ? nullptr : &*item;
}

bool ChatSnapshot::take(const QJsonObject& update)
{
    for (const auto& change : update.value(u"changes"_s).toArray()) {
        if (!apply(change.toObject()))
            return false;
    }
    if (const auto outline = update.value(u"outline"_s).toObject(); !outline.isEmpty()) {
        const auto from = outline.value(u"from"_s).toInt(-1);
        if (from < 0 || from > rows.size() || !outline.value(u"rows"_s).isArray())
            return false;
        while (rows.size() > from)
            rows.removeLast();
        for (const auto& row : outline.value(u"rows"_s).toArray())
            rows.append(row);
    }
    revision = update.value(u"revision"_s).toInteger();
    return true;
}

bool ChatSnapshot::apply(const QJsonObject& change)
{
    const auto kind = text(change, "change");
    if (kind == "text"_L1 || kind == "toolText"_L1)
        return applyText(change);
    if (const auto list = std::ranges::find_if(lists, [&kind](const auto& entry) { return kind == entry.first; }); list != lists.end()) {
        this->*list->second = change.value(kind).toArray();
    } else if (kind == "insert"_L1) {
        const auto index = change.value(u"index"_s).toInt(-1);
        const auto added = change.value(u"items"_s).toArray();
        if (index < 0 || index > items.size() || !change.value(u"items"_s).isArray() || !std::ranges::all_of(added, knownItem))
            return false;
        auto out = items.insert(index, added.size(), QJsonObject {});
        for (const auto& item : added)
            *out++ = item.toObject();
    } else if (kind == "item"_L1) {
        const auto item = change.value(u"item"_s).toObject();
        if (!knownItem(item))
            return false;
        if (auto* known = lastItem(text(item, "id")))
            *known = item;
        else
            items.append(item);
    } else if (kind == "remove"_L1) {
        items.removeIf([id = text(change, "id")](const QJsonObject& item) { return text(item, "id") == id; });
    } else if (kind == "facts"_L1) {
        facts = change.value(u"facts"_s).toObject();
    } else if (kind == "state"_L1) {
        state = text(change, "state");
        now = change.value(u"now"_s).toObject();
        return knownState(state);
    } else if (kind == "reset"_L1) {
        destination = text(change, "destination");
        items.clear();
        rows = asks = tasks = helpers = {};
        return !destination.isEmpty();
    } else {
        return false;
    }
    return true;
}

/// More words of an answer, a thought, a plan or a command. The host can cut a long output in the middle.
bool ChatSnapshot::applyText(const QJsonObject& change)
{
    auto* item = lastItem(text(change, "id"));
    if (!item)
        return false;
    auto values = body(*item);
    if (text(change, "change") == "text"_L1) {
        if (text(values, "kind") != "text"_L1 && text(values, "kind") != "reasoning"_L1)
            return false;
        values.insert(u"text"_s, text(values, "text") + text(change, "text"));
    } else {
        auto tool = toolOf(*item);
        auto detail = detailOf(tool);
        const auto shape = text(detail, "kind");
        if (shape != "command"_L1 && shape != "plan"_L1)
            return false;
        const auto key = shape == "command"_L1 ? u"output"_s : u"text"_s;
        auto words = detail.value(key).toString() + text(change, "text");
        if (const auto clip = change.value(u"clip"_s).toObject(); !clip.isEmpty()) {
            const auto head = clip.value(u"head"_s).toInt(-1);
            const auto tail = clip.value(u"tail"_s).toInt(-1);
            if (head < 0 || tail < 0 || head > words.size() - tail)
                return false;
            words = words.left(head) + text(clip, "separator") + words.right(tail);
        }
        detail.insert(key, words);
        tool.insert(u"detail"_s, detail);
        values.insert(u"tool"_s, tool);
    }
    item->insert(u"body"_s, values);
    return true;
}

}
