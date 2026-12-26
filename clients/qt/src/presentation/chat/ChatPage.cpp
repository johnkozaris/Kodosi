#include "presentation/chat/ChatPage.hpp"
#include "presentation/chat/ChatProse.hpp"
#include "presentation/chat/ChatSnapshot.hpp"
#include "presentation/chat/ChatWords.hpp"

#include <QDateTime>

#include <algorithm>
#include <utility>

using namespace Qt::StringLiterals;

namespace kodosi {
using namespace chat;
namespace {

QVariantMap closing(const QJsonObject& end)
{
    const auto ms = end.value(u"ms"_s).toInteger();
    return { { u"end"_s, text(end, "how") }, { u"worked"_s, ms > 0 ? ChatWords::worked(ms) : QString {} } };
}

/// The items of a row: the one that it is about, and those that belong to it.
QList<QJsonObject> itemsOf(const QJsonObject& row, const QList<QJsonObject>& all)
{
    const auto index = row.value(u"item"_s).toInt(-1);
    if (index < 0 || index >= all.size())
        return {};
    QList<QJsonObject> items { all.at(index) };
    for (const auto& value : row.value(u"rest"_s).toArray()) {
        const auto span = value.toObject();
        const auto first = span.value(u"start"_s).toInt(-1);
        const auto last = span.value(u"end"_s).toInt(-1);
        if (first > index && first < last && last <= all.size())
            items.append(all.sliced(first, last - first));
    }
    return items;
}

QString nowWords(const ChatSnapshot& chat)
{
    if (text(chat.now, "kind") == "tool"_L1) {
        const auto id = text(chat.now, "item");
        const auto item = std::find_if(chat.items.crbegin(), chat.items.crend(),
            [&id](const QJsonObject& item) { return text(item, "id") == id && kindOf(item) == "tool"_L1; });
        if (item != chat.items.crend())
            return text(toolOf(*item), "words");
    }
    return ChatWords::doing(text(chat.now, "kind"));
}

}

void ChatAlbum::add(const QVariantList& more)
{
    for (const auto& picture : more) {
        const auto name = picture.toMap().value(u"name"_s).toString();
        if (name.isEmpty() || names.contains(name))
            continue;
        names.insert(name);
        pictures.append(picture);
    }
}

QVariantList chatPictures(const QJsonValue& pictures, const QString& place, const QString& words)
{
    QVariantList shown;
    for (const auto& value : pictures.toArray()) {
        const auto picture = value.toObject();
        shown.append(QVariantMap { { u"id"_s, place + u'/' + QString::number(shown.size()) }, { u"name"_s, text(picture, "name") },
            { u"width"_s, picture.value(u"width"_s).toInt() }, { u"height"_s, picture.value(u"height"_s).toInt() }, { u"text"_s, words } });
    }
    return shown;
}

void ChatLines::add(const ChatLines& more)
{
    for (auto [id, place] : more.written.asKeyValueRange()) {
        auto shifted = place;
        shifted.line += lines.size();
        written.insert(id, shifted);
    }
    lines += more.lines;
    album.add(more.album.pictures);
    kept.unite(more.kept);
    expandable.unite(more.expandable);
    day = more.day;
    agentBefore = more.agentBefore;
}

ChatPage::ChatPage(const ChatSnapshot& chat, ChatTranscript& thread, const ChatRowLines::Source& source)
    : m_chat(chat)
    , m_thread(thread)
{
    day = source.day;
    agentBefore = source.agentBefore;
    if (!source.items.isEmpty())
        addRow(source.row, source.items);
}

ChatPage::ChatPage(const ChatSnapshot& chat, ChatTranscript& thread, QList<ChatRowLines>& rows)
    : m_chat(chat)
    , m_thread(thread)
{
    rows.resize(chat.rows.size());
    for (qsizetype index = 0; index < rows.size(); ++index) {
        const auto row = chat.rows.at(index).toObject();
        ChatRowLines::Source source { .row = row, .items = itemsOf(row, chat.items), .peers = chat.peers, .folder = thread.folder(),
            .files = thread.files(), .day = day, .agentBefore = agentBefore };
        auto& known = rows[index];
        if (known.source != source)
            known = { .source = source, .made = ChatPage(chat, thread, source) };
        add(known.made);
    }
    const auto starts = [](const QJsonValue& message) { return message.toObject().value(u"starting"_s).toBool(); };
    if (const auto starting = std::ranges::find_if(chat.queued, starts); starting != chat.queued.end())
        addMessage(text(starting->toObject(), "id"), 0, starting->toObject());
    const auto foot = std::find_if(lines.rbegin(), lines.rend(), [](const QVariant& line) {
        const auto values = line.toMap();
        return values.value(u"ends"_s).toBool() || (values.value(u"kind"_s) == "end"_L1 && values.contains(u"text"_s));
    });
    if (foot != lines.rend()) {
        auto latest = foot->toMap();
        latest.insert(u"latest"_s, true);
        *foot = latest;
    }
    if (!chat.now.isEmpty()) {
        auto line = begin(u"now"_s, u"now"_s, 0, true);
        line.insert(u"words"_s, nowWords(chat));
        lines.append(line);
    }
    for (const auto& message : chat.queued) {
        if (!starts(message))
            addQueued(message.toObject());
    }
    for (const auto& helper : chat.helpers)
        addHelper(helper.toObject());
}

/// The first line of another day comes with its date, and the first of an agent after somebody else with its name.
QVariantMap ChatPage::begin(const QString& id, const QString& kind, qint64 at, bool agents)
{
    if (at > 0) {
        const auto date = QDateTime::fromMSecsSinceEpoch(at).date();
        if (day.isValid() && day != date) {
            lines.append(QVariantMap { { u"id"_s, u"day."_s + id }, { u"kind"_s, u"day"_s }, { u"at"_s, at } });
            agentBefore = false;
        }
        day = date;
    }
    const bool goesOn = std::exchange(agentBefore, agents);
    return { { u"id"_s, id }, { u"kind"_s, kind }, { u"at"_s, at }, { u"agents"_s, agents }, { u"lead"_s, agents && !goesOn } };
}

void ChatPage::addRow(const QJsonObject& row, const QList<QJsonObject>& items)
{
    const auto& item = items.first();
    const auto values = body(item);
    const auto id = text(item, "id");
    const auto kind = text(values, "kind");
    const auto at = static_cast<qint64>(item.value(u"at"_s).toDouble());
    if (kind == "person"_L1)
        return addMessage(id, at, values);

    const auto trail = row.value(u"work"_s).toObject();
    const auto end = row.value(u"end"_s).toObject();
    const bool plan = kind == "tool"_L1 && trail.isEmpty();
    const bool answers = kind == "text"_L1 || plan;
    const auto words = wordsOf(item);
    if (end.value(u"separate"_s).toBool()) {
        auto line = begin(kind == "turn"_L1 ? id : u"foot."_s + id, u"end"_s, at, true);
        line.insert(closing(end));
        if (answers && !words.isEmpty())
            line.insert(u"text"_s, words);
        lines.append(line);
        return;
    }
    if (!trail.isEmpty()) {
        auto line = begin(u"work."_s + id, u"work"_s, at, true);
        addTrail(line, trail, items);
        lines.append(line);
        return;
    }
    const bool live = row.value(u"live"_s).toBool();
    const auto note = values.value(u"note"_s).toObject();
    const auto noted = text(note, "kind");
    auto line = begin(id, plan ? u"plan"_s : answers ? u"answer"_s : kind, at, noted != "compacted"_L1 && noted != "reverted"_L1);
    if (answers) {
        kept.insert(id);
        m_thread.show(id, words);
        if (live)
            written.insert(id, { .line = lines.size(), .prose = true });
        line.insert({ { u"live"_s, live }, { u"text"_s, words }, { u"ends"_s, !end.isEmpty() } });
        if (!end.isEmpty())
            line.insert(closing(end));
    } else if (kind == "note"_L1) {
        line.insert({ { u"note"_s, noted }, { u"error"_s, text(note, "error") }, { u"text"_s, text(note, "text") } });
    } else if (kind == "pictures"_L1) {
        const auto pictures = chatPictures(values.value(u"pictures"_s), id, words);
        line.insert({ { u"text"_s, words }, { u"pictures"_s, pictures } });
        album.add(pictures);
    } else if (kind == "reasoning"_L1) {
        expandable.insert(id);
        line.insert({ { u"text"_s, words }, { u"live"_s, live } });
        if (live)
            written.insert(id, { .line = lines.size() });
    } else if (kind == "sources"_L1) {
        expandable.insert(id);
        QVariantList sources;
        for (const auto& member : items)
            sources += body(member).value(u"sources"_s).toArray().toVariantList();
        line.insert(u"sources"_s, sources);
    } else if (kind == "canvasFile"_L1) {
        line.insert(values.toVariantMap());
    }
    lines.append(line);
}

void ChatPage::addMessage(const QString& id, qint64 at, const QJsonObject& message)
{
    auto line = begin(id, u"person"_s, at, false);
    expandable.insert(id + u".note"_s);
    const auto by = message.value(u"by"_s).toObject();
    line.insert(contents(message, id));
    line.insert({ { u"byId"_s, text(by, "id") }, { u"byName"_s, text(by, "name") } });
    if (const auto relay = message.value(u"relay"_s).toObject(); !relay.isEmpty()) {
        auto shown = relay.toVariantMap();
        shown.insert(u"sessionId"_s, peerSession(text(relay, "session"), relay.value(u"sessionId"_s)));
        line.insert(u"relay"_s, shown);
    }
    lines.append(line);
}

void ChatPage::addQueued(const QJsonObject& message)
{
    const auto id = text(message, "id");
    auto entry = contents(message, u"queued."_s + id);
    entry.insert({ { u"id"_s, id }, { u"refused"_s, text(message, "refused") }, { u"terminal"_s, message.value(u"terminal"_s).toBool() },
        { u"given"_s, text(message, "given") } });
    queued.append(entry);
}

void ChatPage::addHelper(const QJsonObject& helper)
{
    const auto id = text(helper, "id");
    const auto key = id + u".said"_s;
    kept.insert(key);
    const auto said = m_thread.said(key, text(helper, "said"));
    QVariantMap entry { { u"id"_s, id }, { u"name"_s, text(helper, "name") }, { u"task"_s, text(helper, "task") },
        { u"steps"_s, helper.value(u"steps"_s).toInt() }, { u"said"_s, said.rich }, { u"saidWords"_s, said.plain } };
    if (const auto doing = helper.value(u"doing"_s).toObject(); !doing.isEmpty()) {
        entry.insert(u"doing"_s, QVariantMap { { u"kind"_s, text(doing, "kind") }, { u"target"_s, text(doing, "target") },
            { u"icon"_s, ChatWords::icon(text(doing, "kind")) } });
    }
    helpers.append(entry);
}

QVariantMap ChatPage::contents(const QJsonObject& message, const QString& place)
{
    const auto pictures = chatPictures(message.value(u"pictures"_s), place);
    album.add(pictures);
    QStringList files;
    for (const auto& file : message.value(u"files"_s).toArray())
        files.append(text(file.toObject(), "name"));
    QVariantList mentions;
    for (const auto& value : message.value(u"mentions"_s).toArray()) {
        const auto mention = value.toObject();
        const auto name = text(mention, "name");
        mentions.append(QVariantMap { { u"id"_s, peerSession(name) }, { u"name"_s, name }, { u"kind"_s, u"terminal"_s },
            { u"program"_s, text(mention, "agent") } });
    }
    QVariantMap contents { { u"text"_s, text(message, "text") }, { u"pictures"_s, pictures }, { u"files"_s, files },
        { u"mentions"_s, mentions } };
    for (const auto part : { "handoff"_L1, "fromNote"_L1 }) {
        if (const auto value = message.value(part).toObject(); !value.isEmpty())
            contents.insert(QString(part), value.toVariantMap());
    }
    return contents;
}

/// The session of another agent. Two with the same name are nobody in particular.
QString ChatPage::peerSession(const QString& name, const QJsonValue& id) const
{
    QStringList found;
    for (const auto& value : m_chat.peers) {
        const auto peer = value.toObject();
        if (id.isString() ? peer.value(u"terminal"_s) == id : !name.isEmpty() && name.compare(text(peer, "name"), Qt::CaseInsensitive) == 0)
            found.append(text(peer, "terminal"));
    }
    return found.size() == 1 ? found.first() : QString {};
}

}
