#include "presentation/dosi/DosiModel.hpp"
#include "presentation/CanvasModel.hpp"
#include "presentation/DesktopStateModel.hpp"
#include "presentation/ProjectsModel.hpp"
#include "presentation/SessionActionsModel.hpp"
#include "presentation/SessionCatalogModel.hpp"
#include "presentation/dosi/DosiItem.hpp"
#include "presentation/dosi/DosiWords.hpp"
#include "runtime/CommandSink.hpp"
#include "runtime/RuntimeCall.hpp"

#include <QDateTime>
#include <QJsonArray>
#include <QLocale>
#include <kodosi_runtime.h>

#include <algorithm>
#include <ranges>
#include <utility>

using namespace Qt::StringLiterals;

namespace kodosi {
using namespace dosi;
namespace {
QList<QJsonObject> itemsOf(const QJsonObject& page)
{
    QList<QJsonObject> items;
    for (const auto& item : page["items"_L1].toArray())
        items.append(item.toObject());
    return items;
}

QString conversationOf(const QJsonObject& snapshot)
{
    return snapshot["conversation"_L1]["id"_L1].toString();
}

/// Whether the next state of an item only adds words to the known one.
bool grows(QJsonObject known, QJsonObject next)
{
    auto had = body(known);
    auto has = body(next);
    const auto kind = text(has, "kind");
    if ((kind != "text"_L1 && kind != "reasoning"_L1) || !has.value("live"_L1).toBool())
        return false;
    const auto before = had.take("text"_L1).toString();
    if (before.isEmpty() || !has.take("text"_L1).toString().startsWith(before))
        return false;
    known.insert("body"_L1, had);
    next.insert("body"_L1, has);
    return known == next;
}
}

DosiModel::DosiModel(CommandSink& commands, SessionCatalogModel& sessions, CanvasModel& canvas, DesktopStateModel& desktop,
    ProjectsModel& projects, SessionActionsModel& actions)
    : m_commands(commands)
    , m_sessions(sessions)
    , m_canvas(canvas)
    , m_desktop(desktop)
    , m_projects(projects)
    , m_actions(actions)
    , m_instructions(commands, u"instructions"_s)
    , m_memory(commands, u"memory"_s)
{
    commands.hear("dosi.snapshot"_L1, this, [this](const QJsonObject& event) { receive(event["dosi"_L1].toObject()); });
    commands.hear("dosi.item"_L1, this, [this](const QJsonObject& event) { upsert(event["item"_L1].toObject()); });
    connect(&sessions, &SessionCatalogModel::dosiCanvasesChanged, this, &DosiModel::canvasChanged);
    connect(&desktop, &DesktopStateModel::dosiCanvasChanged, this, &DosiModel::canvasChanged);
    connect(&desktop, &DesktopStateModel::dosiOpenChanged, this, &DosiModel::refreshSeen);
    connect(&desktop, &DesktopStateModel::sidebarOpenChanged, this, &DosiModel::refreshSeen);
    // The rows name sessions, projects and files on Dosi's canvas.
    const auto refresh = [this] {
        if (!m_items.isEmpty())
            rebuild(false);
    };
    connect(&sessions, &SessionCatalogModel::changed, this, refresh);
    connect(&sessions, &SessionCatalogModel::dosiCanvasesChanged, this, refresh);
    connect(&projects, &ProjectsModel::catalogChanged, this, refresh);
    connect(&m_attachments, &DraftAttachments::refused, this, [this](const QString& reason) {
        if (!reason.isEmpty())
            m_commands.report(reason);
    });
}

QString DosiModel::state() const
{
    return m_snapshot["state"_L1].toString(u"unavailable"_s);
}

bool DosiModel::busy() const
{
    const auto value = state();
    return value == "working"_L1 || value == "stopping"_L1;
}

bool DosiModel::workingHere() const
{
    return m_snapshot["workingHere"_L1].toBool();
}

QString DosiModel::mood() const
{
    const auto value = state();
    if (value == "unavailable"_L1 || value == "off"_L1)
        return u"off"_s;
    if (value == "stopping"_L1)
        return value;
    const auto last = m_items.isEmpty() ? QJsonObject {} : body(m_items.last());
    const auto kind = text(last, "kind");
    if (value != "working"_L1) {
        if (value == "idle"_L1 && asking())
            return u"asking"_s;
        return value == "idle"_L1 && kind == "notice"_L1 && text(last, "tone") != "stopped"_L1 ? u"stuck"_s : u"resting"_s;
    }
    if (kind == "text"_L1 && last["live"_L1].toBool())
        return u"talking"_s;
    if (kind == "question"_L1)
        return u"asking"_s;
    if (kind == "tool"_L1 && text(last, "status") == "running"_L1) {
        static const QStringList reads { u"look"_s, u"read"_s, u"wait"_s, u"search"_s, u"fetch"_s };
        return reads.contains(text(last, "action")) ? u"reading"_s : u"working"_s;
    }
    return u"thinking"_s;
}

QString DosiModel::line() const
{
    const auto value = state();
    if (value == "unavailable"_L1)
        return tr("Set up Dosi");
    if (value == "stopping"_L1)
        return tr("Dosi is stopping");
    if (value == "working"_L1) {
        const auto computer = m_snapshot["remote"_L1]["computer"_L1].toString();
        return computer.isEmpty() ? tr("Dosi is working") : tr("Dosi is working on %1").arg(computer);
    }
    if (asking())
        return tr("Dosi has a question");
    return unseen() ? tr("Dosi answered") : tr("Ask Dosi");
}

bool DosiModel::unseen() const
{
    return !busy() && !m_items.isEmpty() && turnOf(m_items.last()) != m_seenTurn && kindOf(m_items.last()) != "person"_L1;
}

bool DosiModel::asking() const
{
    return std::ranges::any_of(m_items, openQuestion, body);
}

QVariantList DosiModel::touched() const
{
    QVariantList result;
    if (!busy() || m_items.isEmpty())
        return result;
    const auto turn = turnOf(m_items.last());
    QStringList keys;
    for (const auto& item : m_items | std::views::reverse) {
        if (result.size() == 3)
            break;
        if (turnOf(item) != turn || kindOf(item) != "tool"_L1)
            continue;
        const auto target = body(item)["target"_L1].toObject();
        const auto kind = text(target, "kind");
        const auto value = text(target, "value");
        const auto key = kind + u':' + value;
        const auto id = named(kind, value).id;
        if (id.isEmpty() || keys.contains(key))
            continue;
        keys.append(key);
        result.prepend(QVariantMap { { u"kind"_s, kind }, { u"id"_s, id }, { u"key"_s, key } });
    }
    return result;
}

QString DosiModel::liveTurn() const
{
    return busy() && !m_items.isEmpty() ? turnOf(m_items.last()) : QString {};
}

bool DosiModel::pending() const
{
    if (state() != "working"_L1 || !m_snapshot["remote"_L1].toObject().isEmpty())
        return false;
    return std::ranges::none_of(m_items, [turn = liveTurn()](const QJsonObject& item) {
        const auto content = body(item);
        return turnOf(item) == turn
            && (content["live"_L1].toBool() || openQuestion(content) || text(content, "status") == "running"_L1);
    });
}

QVariantMap DosiModel::details() const
{
    QStringList agents;
    for (const auto& value : m_snapshot["agents"_L1].toArray()) {
        const auto agent = value.toObject();
        if (agent["installed"_L1].toBool())
            agents.append(text(agent, "agent"));
    }
    const bool shared = m_snapshot["shared"_L1].toBool();
    const auto place = shared ? tr("on all your computers") : tr("on this computer");
    const auto started = m_snapshot["conversation"_L1]["startedAt"_L1];
    const auto since = started.isDouble()
        ? tr("Started %1, %2").arg(QLocale().toString(QDateTime::fromMSecsSinceEpoch(started.toInteger()), QLocale::ShortFormat), place)
        : place;
    return { { u"remote"_s, m_snapshot["remote"_L1]["computer"_L1].toString() }, { u"earlier"_s, m_earlier },
        { u"loadingEarlier"_s, m_commands.asks(this, "dosi.history"_L1) },
        { u"queued"_s, m_snapshot["queued"_L1].toArray().toVariantList() }, { u"shared"_s, shared },
        { u"syncProblem"_s, text(m_snapshot, "syncProblem") }, { u"folder"_s, text(m_snapshot, "folder") },
        { u"conversation"_s, since }, { u"setup"_s, m_snapshot["setup"_L1].toObject().toVariantMap() }, { u"agents"_s, agents } };
}

QVariantMap DosiModel::canvas() const
{
    const auto canvases = m_sessions.dosiCanvases();
    const auto picked = m_desktop.dosiCanvasComputer();
    const auto wanted = picked.isEmpty() ? m_snapshot["last"_L1]["device"_L1].toString() : picked;
    const auto found = std::ranges::find_if(
        canvases, [&](const QVariant& canvas) { return canvas.toMap().value(u"computerId"_s).toString() == wanted; });
    return found != canvases.end() ? found->toMap() : canvases.value(0).toMap();
}

DosiModel::Named DosiModel::named(const QString& kind, const QString& reference) const
{
    if (reference.isEmpty())
        return {};
    QList<Named> exact;
    QList<Named> near;
    const auto compare = [&](const QString& id, const QString& name) {
        if (id == reference || name == reference)
            exact.append({ .id = id, .name = name });
        else if ((reference.size() >= 4 && id.endsWith(reference)) || name.compare(reference, Qt::CaseInsensitive) == 0)
            near.append({ .id = id, .name = name });
    };
    if (kind == "terminal"_L1) {
        for (const auto& session : m_sessions.all())
            compare(session.id, session.name);
    } else if (kind == "project"_L1) {
        for (const auto& entry : m_projects.projects()) {
            const auto project = entry.toMap();
            compare(project.value(u"id"_s).toString(), project.value(u"name"_s).toString());
        }
    }
    const auto& found = exact.isEmpty() ? near : exact;
    return found.size() == 1 ? found.first() : Named {};
}

void DosiModel::setDraft(const QString& draft)
{
    if (std::exchange(m_draft, draft) != draft)
        emit draftChanged();
}

void DosiModel::addPicked(const QList<QUrl>& files, quint64 version)
{
    if (version == m_attachments.version() && !files.isEmpty())
        m_attachments.addFiles(files);
}

void DosiModel::ask(const QString& words)
{
    const auto written = m_draft.trimmed();
    setDraft(written.isEmpty() ? words : written + u'\n' + words);
    m_desktop.openDosi();
    emit asked();
}

QJsonObject DosiModel::context() const
{
    QJsonObject shown;
    QString terminal;
    if (m_desktop.activeView() == DesktopStateModel::Sessions) {
        terminal = m_desktop.selectedSessionId();
    } else if (const auto project = m_projects.selectedProjectId();
        m_desktop.activeView() == DesktopStateModel::Projects && !project.isEmpty()) {
        shown.insert("project"_L1, project);
        terminal = m_projects.presentation().value(u"terminal"_s).toString();
    }
    if (!terminal.isEmpty())
        shown.insert("terminal"_L1, terminal);
    return shown;
}

void DosiModel::send(const QString& words)
{
    const bool draft = words.isEmpty();
    const auto written = draft ? m_draft : words;
    const auto said = written.trimmed();
    if (state() == "unavailable"_L1 || (said.isEmpty() && (!draft || m_attachments.empty())))
        return;
    QJsonObject message { { u"text"_s, said } };
    if (const auto where = context(); !where.isEmpty())
        message.insert("context"_L1, where);
    if (!draft) {
        m_commands.perform("dosi.send"_L1, message);
        return;
    }
    if (sending() || m_attachments.preparing() > 0)
        return;
    const auto attached = m_attachments.contents();
    if (!attached.pictures.isEmpty())
        message.insert("pictures"_L1, QJsonArray::fromStringList(attached.pictures));
    if (!attached.files.isEmpty())
        message.insert("files"_L1, QJsonArray::fromStringList(attached.files));
    m_attachments.beginSend();
    m_commands.ask("dosi.send"_L1, message, this, [this, written](const CommandSink::Answer& answer) {
        m_attachments.endSend(answer.has_value());
        // The words stay in the box until they are received. What someone typed meanwhile stays after that.
        if (answer && m_draft.startsWith(written)) {
            auto start = written.size();
            while (start < m_draft.size() && m_draft.at(start).isSpace())
                ++start;
            m_draft = m_draft.sliced(start);
        }
        emit draftChanged();
        if (!answer)
            m_commands.report(answer.error());
    });
    emit draftChanged();
}

void DosiModel::stop()
{
    m_commands.perform("dosi.stop"_L1);
}

void DosiModel::unqueue(const QString& id)
{
    m_commands.perform("dosi.unqueue"_L1, { { u"queuedId"_s, id } });
}

void DosiModel::use(bool on)
{
    m_desktop.setDosiOn(on);
    m_commands.perform("dosi.use"_L1, { { u"on"_s, on } });
}

void DosiModel::answer(const QString& itemId, const QStringList& choices)
{
    m_commands.perform("dosi.answer"_L1, { { u"itemId"_s, itemId }, { u"choices"_s, QJsonArray::fromStringList(choices) } });
}

void DosiModel::renew()
{
    m_commands.perform("dosi.new"_L1);
}

void DosiModel::choose(const QVariantMap& change)
{
    const auto type = change.value(u"type"_s).toString();
    QJsonObject value { { u"type"_s, type } };
    for (const auto& key : type == "pick"_L1 ? QStringList { u"agent"_s, u"account"_s, u"model"_s, u"effort"_s } : QStringList { u"agent"_s }) {
        const auto chosen = change.value(key).toString();
        value.insert(key, chosen.isEmpty() ? QJsonValue() : QJsonValue(chosen));
    }
    m_commands.ask("dosi.setup"_L1, { { u"change"_s, value } }, this, [this](const CommandSink::Answer& answer) {
        if (answer)
            emit saved();
        else
            m_commands.report(answer.error());
    });
}

QVariantMap DosiModel::memoryUsage(const QString& text)
{
    const auto bytes = text.toUtf8();
    const auto usage = kodosi_dosi_memory_usage(runtimeBytes(bytes), runtimeSize(bytes));
    return { { u"lines"_s, static_cast<int>(usage.lines) }, { u"maxLines"_s, static_cast<int>(usage.max_lines) },
        { u"bytes"_s, bytes.size() }, { u"maxBytes"_s, static_cast<int>(usage.max_bytes) }, { u"valid"_s, usage.valid } };
}

void DosiModel::loadEarlier()
{
    if (!m_earlier || m_items.isEmpty() || m_commands.asks(this, "dosi.history"_L1))
        return;
    const auto first = idOf(m_items.first());
    m_commands.ask("dosi.history"_L1, { { u"before"_s, first } }, this, [this, first](const CommandSink::Answer& answer) {
        if (!answer)
            m_commands.report(answer.error());
        else if (!m_items.isEmpty() && idOf(m_items.first()) == first)
            prepend(answer->value("page"_L1).toObject());
        rebuild();
    });
    emit changed();
}

void DosiModel::prepend(const QJsonObject& page)
{
    auto earlier = itemsOf(page);
    earlier.removeIf([this](const QJsonObject& item) { return std::ranges::contains(m_items, idOf(item), idOf); });
    m_items = earlier + m_items;
    m_earlier = page["earlier"_L1].toBool();
}

void DosiModel::open(const QString& place, const QString& value)
{
    if (place == "terminals"_L1)
        return m_desktop.setActiveView(DesktopStateModel::Sessions);
    const auto id = named(place, value).id;
    if (id.isEmpty())
        return;
    if (place == "terminal"_L1)
        m_actions.activate(id);
    else
        m_projects.show(id);
}

void DosiModel::show(const QString& itemId, const QString& sessionId, const QString& key)
{
    const auto found = std::ranges::find(m_items, itemId, idOf);
    if (found == m_items.end() || sessionId.isEmpty() || key.isEmpty())
        return;
    const auto place = confirmedCanvas(*found);
    if (place.value(u"canvasId"_s) != sessionId || place.value(u"key"_s) != key)
        return;
    m_desktop.setDosiCanvasComputer(place.value(u"computerId"_s).toString());
    m_canvas.reveal(sessionId, key);
    m_desktop.openDosi();
    m_desktop.setDosiCanvasShown(true);
}

QString DosiModel::moodLabel(const QString& name)
{
    return DosiWords::mood(name);
}

void DosiModel::receive(const QJsonObject& snapshot)
{
    const auto conversation = conversationOf(snapshot);
    const bool replaced = m_snapshot.isEmpty() || conversationOf(m_snapshot) != conversation;
    const bool moved = m_snapshot.value("last"_L1) != snapshot["last"_L1];
    m_snapshot = snapshot;
    m_snapshot.remove("items"_L1);
    m_memory.setProblem(text(snapshot, "memoryProblem"));
    m_instructions.setProblem(text(snapshot, "instructionsProblem"));
    if (moved)
        emit canvasChanged();
    m_desktop.setDosiOn(state() != "off"_L1);
    const auto items = itemsOf(snapshot);
    const bool earlier = snapshot["earlier"_L1].toBool();
    // The earlier items that the person already loaded stay above the ones of the snapshot.
    const auto start = !replaced && earlier && !items.isEmpty() ? std::ranges::find(m_items, idOf(items.first()), idOf) : m_items.end();
    if (start == m_items.end()) {
        m_items = items;
        m_earlier = earlier;
    } else {
        m_items = m_items.first(start - m_items.begin()) + items;
    }
    if (!m_primed && !conversation.isEmpty()) {
        m_primed = true;
        if (!busy() && !m_items.isEmpty())
            m_seenTurn = turnOf(m_items.last());
    }
    rebuild();
}

void DosiModel::upsert(const QJsonObject& item)
{
    const auto found = std::ranges::find(m_items, idOf(item), idOf);
    if (found == m_items.end()) {
        m_items.append(item);
    } else {
        const bool grew = grows(*found, item);
        *found = item;
        if (grew && grow(item))
            return;
    }
    touch(item);
    rebuild();
}

void DosiModel::touch(const QJsonObject& item)
{
    const auto content = body(item);
    const auto target = content["target"_L1].toObject();
    if (text(content, "kind") != "tool"_L1 || text(target, "kind") != "terminal"_L1)
        return;
    const auto session = named(u"terminal"_s, text(target, "value")).id;
    if (session.isEmpty())
        return;
    const auto id = idOf(item);
    auto current = m_touches.value(session).toMap();
    if (!m_touched.contains(id)) {
        if (m_touched.size() >= 512)
            m_touched.clear();
        m_touched.insert(id);
        current = { { u"count"_s, current.value(u"count"_s).toInt() + 1 }, { u"item"_s, id } };
    } else if (current.value(u"item"_s) != id) {
        return;
    }
    static const QStringList shown { u"type"_s, u"press"_s, u"interrupt"_s };
    current.insert({ { u"said"_s, content["words"_L1]["said"_L1].toVariant() },
        { u"running"_s, text(content, "status") == "running"_L1 }, { u"shows"_s, shown.contains(text(content, "action")) } });
    m_touches.insert(session, current);
    emit touchesChanged();
}

bool DosiModel::shown() const
{
    return m_desktop.dosiOpen() && m_desktop.sidebarOpen();
}

void DosiModel::refreshSeen()
{
    if (shown() && !m_items.isEmpty() && std::exchange(m_seenTurn, turnOf(m_items.last())) != m_seenTurn)
        emit changed();
}

void DosiModel::reset()
{
    m_attachments.clear();
    m_draft.clear();
    m_snapshot = {};
    m_items.clear();
    showRows({});
    m_terminalQuestions.clear();
    m_touches.clear();
    m_touched.clear();
    m_instructions.reset();
    m_memory.reset();
    m_seenTurn.clear();
    m_primed = false;
    m_earlier = false;
    emit draftChanged();
    emit changed();
    emit touchesChanged();
}

}
