#include "presentation/dosi/DosiModel.hpp"
#include "presentation/CanvasModel.hpp"
#include "presentation/DesktopStateModel.hpp"
#include "presentation/ProjectsModel.hpp"
#include "presentation/SessionActionsModel.hpp"
#include "presentation/SessionCatalogModel.hpp"
#include "presentation/Workspace.hpp"
#include "presentation/dosi/DosiItem.hpp"
#include "presentation/dosi/DosiWords.hpp"

#include <QJsonArray>
#include <QLocale>
#include <kodosi_runtime.h>

#include <algorithm>
#include <utility>

namespace kodosi {
using namespace dosi;
namespace {
const auto writtenDraft = QStringLiteral("draft");

bool grows(const QVariantMap& known, const QVariantMap& next)
{
    auto had = bodyOf(known);
    auto has = bodyOf(next);
    const auto kind = has.value(QStringLiteral("kind")).toString();
    if ((kind != QStringLiteral("text") && kind != QStringLiteral("reasoning")) || !has.value(QStringLiteral("live")).toBool())
        return false;
    const auto before = had.take(QStringLiteral("text")).toString();
    if (before.isEmpty() || !has.take(QStringLiteral("text")).toString().startsWith(before))
        return false;
    auto rest = known;
    auto restNext = next;
    rest.insert(QStringLiteral("body"), had);
    restNext.insert(QStringLiteral("body"), has);
    return rest == restNext;
}
}

DosiModel::DosiModel(Workspace& workspace, SessionCatalogModel& sessions)
    : m_workspace(workspace)
    , m_sessions(sessions)
    , m_instructions(*this, QStringLiteral("instructions"))
    , m_memory(*this, QStringLiteral("memory"))
{
    connect(&sessions, &SessionCatalogModel::changed, this, [this] {
        if (!m_items.isEmpty())
            rebuild(false);
    });
    connect(&workspace.m_projects, &ProjectsModel::catalogChanged, this, [this] {
        if (!m_items.isEmpty())
            rebuild(false);
    });
    connect(&workspace.m_desktop, &DesktopStateModel::dosiOpenChanged, this, &DosiModel::refreshSeen);
    connect(&workspace.m_desktop, &DesktopStateModel::sidebarOpenChanged, this, &DosiModel::refreshSeen);
    connect(&sessions, &SessionCatalogModel::dosiCanvasesChanged, this, &DosiModel::canvasChanged);
    connect(&sessions, &SessionCatalogModel::dosiCanvasesChanged, this, [this] {
        if (!m_items.isEmpty())
            rebuild(false);
    });
    connect(&workspace.m_desktop, &DesktopStateModel::dosiCanvasChanged, this, &DosiModel::canvasChanged);
    connect(&m_attachments, &DraftAttachments::refused, this, [this](const QString& reason) {
        if (!reason.isEmpty())
            m_workspace.setError(reason);
    });
}

QString DosiModel::state() const
{
    const auto value = m_snapshot.value(QStringLiteral("state")).toString();
    return value.isEmpty() ? QStringLiteral("unavailable") : value;
}

bool DosiModel::busy() const
{
    const auto value = state();
    return value == QStringLiteral("working") || value == QStringLiteral("stopping");
}

bool DosiModel::workingHere() const
{
    return m_snapshot.value(QStringLiteral("workingHere")).toBool();
}

QString DosiModel::mood() const
{
    const auto value = state();
    if (value == QStringLiteral("unavailable") || value == QStringLiteral("off"))
        return QStringLiteral("off");
    if (value == QStringLiteral("stopping"))
        return QStringLiteral("stopping");
    if (value != QStringLiteral("working")) {
        if (value == QStringLiteral("idle") && asking())
            return QStringLiteral("asking");
        if (value == QStringLiteral("idle") && !m_items.isEmpty() && kindOf(m_items.last()) == QStringLiteral("notice")
            && bodyOf(m_items.last()).value(QStringLiteral("tone")).toString() != QStringLiteral("stopped"))
            return QStringLiteral("stuck");
        return QStringLiteral("resting");
    }
    if (m_items.isEmpty())
        return QStringLiteral("thinking");
    const auto content = bodyOf(m_items.last());
    const auto last = content.value(QStringLiteral("kind")).toString();
    const auto live = content.value(QStringLiteral("live")).toBool();
    if (last == QStringLiteral("reasoning") && live)
        return QStringLiteral("thinking");
    if (last == QStringLiteral("text") && live)
        return QStringLiteral("talking");
    if (last == QStringLiteral("question"))
        return QStringLiteral("asking");
    if (last == QStringLiteral("tool") && content.value(QStringLiteral("status")).toString() == QStringLiteral("running")) {
        static const QStringList reads { QStringLiteral("look"), QStringLiteral("read"), QStringLiteral("wait"),
            QStringLiteral("search"), QStringLiteral("fetch") };
        return reads.contains(content.value(QStringLiteral("action")).toString()) ? QStringLiteral("reading")
                                                                                   : QStringLiteral("working");
    }
    return QStringLiteral("thinking");
}

QString DosiModel::line() const
{
    const auto value = state();
    if (value == QStringLiteral("unavailable"))
        return tr("Set up Dosi");
    if (value == QStringLiteral("stopping"))
        return tr("Dosi is stopping");
    if (value == QStringLiteral("working")) {
        const auto computer = m_snapshot.value(QStringLiteral("remote")).toObject().value(QStringLiteral("computer")).toString();
        return computer.isEmpty() ? tr("Dosi is working") : tr("Dosi is working on %1").arg(computer);
    }
    if (asking())
        return tr("Dosi has a question");
    return unseen() ? tr("Dosi answered") : tr("Ask Dosi");
}

bool DosiModel::unseen() const
{
    return !busy() && !m_items.isEmpty() && turnOf(m_items.last()) != m_seenTurn
        && kindOf(m_items.last()) != QStringLiteral("person");
}

bool DosiModel::asking() const
{
    return std::any_of(m_items.cbegin(), m_items.cend(), [](const QVariant& item) { return openQuestion(bodyOf(item)); });
}

QVariantList DosiModel::touched() const
{
    QVariantList result;
    if (!busy() || m_items.isEmpty())
        return result;
    const auto turn = turnOf(m_items.last());
    QStringList keys;
    for (auto item = m_items.crbegin(); item != m_items.crend() && result.size() < 3; ++item) {
        if (turnOf(*item) != turn || kindOf(*item) != QStringLiteral("tool"))
            continue;
        const auto target = bodyOf(*item).value(QStringLiteral("target")).toMap();
        const auto kind = target.value(QStringLiteral("kind")).toString();
        const auto value = target.value(QStringLiteral("value")).toString();
        const auto key = kind + QLatin1Char(':') + value;
        if ((kind != QStringLiteral("terminal") && kind != QStringLiteral("project")) || keys.contains(key))
            continue;
        const auto id = kind == QStringLiteral("terminal") ? terminalId(value) : projectId(value);
        if (id.isEmpty())
            continue;
        keys.append(key);
        result.prepend(QVariantMap { { QStringLiteral("kind"), kind }, { QStringLiteral("id"), id }, { QStringLiteral("key"), key } });
    }
    return result;
}

QString DosiModel::liveTurn() const
{
    return busy() && !m_items.isEmpty() ? turnOf(m_items.last()) : QString {};
}

bool DosiModel::pending() const
{
    if (state() != QStringLiteral("working") || !m_snapshot.value(QStringLiteral("remote")).toObject().isEmpty())
        return false;
    if (m_items.isEmpty())
        return true;
    const auto turn = turnOf(m_items.last());
    for (auto item = m_items.crbegin(); item != m_items.crend() && turnOf(*item) == turn; ++item) {
        const auto content = bodyOf(*item);
        if (content.value(QStringLiteral("live")).toBool() || openQuestion(content)
            || content.value(QStringLiteral("status")).toString() == QStringLiteral("running"))
            return false;
    }
    return true;
}

QVariantMap DosiModel::details() const
{
    QStringList agents;
    for (const auto& value : m_snapshot.value(QStringLiteral("agents")).toArray()) {
        const auto agent = value.toObject();
        if (agent.value(QStringLiteral("installed")).toBool())
            agents.append(agent.value(QStringLiteral("agent")).toString());
    }
    const auto shared = m_snapshot.value(QStringLiteral("shared")).toBool();
    const auto started = m_snapshot.value(QStringLiteral("conversation")).toObject().value(QStringLiteral("startedAt"));
    const auto place = shared ? tr("on all your computers") : tr("on this computer");
    const auto conversation = started.isDouble()
        ? tr("Started %1, %2").arg(QLocale().toString(QDateTime::fromMSecsSinceEpoch(started.toInteger()), QLocale::ShortFormat), place)
        : place;
    return {
        { QStringLiteral("remote"), m_snapshot.value(QStringLiteral("remote")).toObject().value(QStringLiteral("computer")).toString() },
        { QStringLiteral("earlier"), m_earlier },
        { QStringLiteral("loadingEarlier"), m_loadingEarlier },
        { QStringLiteral("queued"), m_snapshot.value(QStringLiteral("queued")).toArray().toVariantList() },
        { QStringLiteral("shared"), shared },
        { QStringLiteral("syncProblem"), m_snapshot.value(QStringLiteral("syncProblem")).toString() },
        { QStringLiteral("folder"), m_snapshot.value(QStringLiteral("folder")).toString() },
        { QStringLiteral("conversation"), conversation },
        { QStringLiteral("setup"), m_snapshot.value(QStringLiteral("setup")).toObject().toVariantMap() },
        { QStringLiteral("agents"), agents },
    };
}

void DosiModel::setDraft(const QString& draft)
{
    if (m_draft == draft)
        return;
    m_draft = draft;
    emit draftChanged();
}

void DosiModel::addPicked(const QList<QUrl>& files, quint64 version)
{
    if (version == m_attachments.version() && !files.isEmpty())
        m_attachments.addFiles(files);
}

void DosiModel::finishSend(bool accepted)
{
    const auto words = std::exchange(m_sentWords, {});
    m_attachments.endSend(accepted);
    // What someone typed meanwhile stays.
    if (accepted && m_draft.startsWith(words)) {
        auto start = words.size();
        while (start < m_draft.size() && m_draft.at(start).isSpace())
            ++start;
        m_draft = m_draft.sliced(start);
    }
    emit draftChanged();
}

QVariantMap DosiModel::canvas() const
{
    const auto canvases = m_sessions.dosiCanvases();
    const auto picked = m_workspace.m_desktop.dosiCanvasComputer();
    const auto wanted = picked.isEmpty()
        ? m_snapshot.value(QStringLiteral("last")).toObject().value(QStringLiteral("device")).toString() : picked;
    for (const auto& canvas : canvases) {
        if (const auto fields = canvas.toMap(); fields.value(QStringLiteral("computerId")).toString() == wanted)
            return fields;
    }
    return canvases.isEmpty() ? QVariantMap {} : canvases.first().toMap();
}

void DosiModel::ask(const QString& words)
{
    const auto written = m_draft.trimmed();
    setDraft(written.isEmpty() ? words : written + QLatin1Char('\n') + words);
    m_workspace.m_desktop.openDosi();
    emit asked();
}

QJsonObject DosiModel::context() const
{
    const auto& desktop = m_workspace.m_desktop;
    QString terminal;
    QString project;
    if (desktop.activeView() == DesktopStateModel::Sessions) {
        terminal = desktop.selectedSessionId();
    } else if (desktop.activeView() == DesktopStateModel::Projects) {
        project = m_workspace.m_projects.selectedProjectId();
        if (!project.isEmpty())
            terminal = m_workspace.m_projects.presentation().value(QStringLiteral("terminal")).toString();
    }
    if (terminal.isEmpty() && project.isEmpty())
        return {};
    return { { QStringLiteral("terminal"), optional(terminal) }, { QStringLiteral("project"), optional(project) } };
}

void DosiModel::send(const QString& text)
{
    const bool draft = text.isEmpty();
    const auto message = (draft ? m_draft : text).trimmed();
    if (state() == QStringLiteral("unavailable") || (message.isEmpty() && (!draft || m_attachments.empty())))
        return;
    const auto type = QStringLiteral("dosi.send");
    QJsonObject values { { QStringLiteral("text"), message } };
    if (const auto where = context(); !where.isEmpty())
        values.insert(QStringLiteral("context"), where);
    if (!draft) {
        request(type, values, QString {});
        return;
    }
    if (sending() || m_attachments.preparing() > 0)
        return;
    const auto attached = m_attachments.contents();
    if (!attached.pictures.isEmpty())
        values.insert(QStringLiteral("pictures"), QJsonArray::fromStringList(attached.pictures));
    if (!attached.files.isEmpty())
        values.insert(QStringLiteral("files"), QJsonArray::fromStringList(attached.files));
    if (request(type, std::move(values), writtenDraft).isEmpty())
        return;
    m_sentWords = m_draft;
    m_attachments.beginSend();
    emit draftChanged();
}

void DosiModel::stop()
{
    request(QStringLiteral("dosi.stop"));
}

void DosiModel::unqueue(const QString& id)
{
    request(QStringLiteral("dosi.unqueue"), { { QStringLiteral("queuedId"), id } });
}

void DosiModel::use(bool on)
{
    m_workspace.m_desktop.setDosiOn(on);
    request(QStringLiteral("dosi.use"), { { QStringLiteral("on"), on } });
}

void DosiModel::answer(const QString& itemId, const QStringList& choices)
{
    request(QStringLiteral("dosi.answer"),
        { { QStringLiteral("itemId"), itemId }, { QStringLiteral("choices"), QJsonArray::fromStringList(choices) } });
}

void DosiModel::renew()
{
    request(QStringLiteral("dosi.new"));
}

void DosiModel::choose(const QVariantMap& change)
{
    QJsonObject value { { QStringLiteral("type"), change.value(QStringLiteral("type")).toString() } };
    const QStringList keys = value.value(QStringLiteral("type")).toString() == QStringLiteral("pick")
        ? QStringList { QStringLiteral("agent"), QStringLiteral("account"), QStringLiteral("model"), QStringLiteral("effort") }
        : QStringList { QStringLiteral("agent") };
    for (const auto& key : keys)
        value.insert(key, optional(change.value(key).toString()));
    request(QStringLiteral("dosi.setup"), { { QStringLiteral("change"), value } }, QString {});
}

QVariantMap DosiModel::memoryUsage(const QString& text)
{
    const auto bytes = text.toUtf8();
    const auto usage = kodosi_dosi_memory_usage(
        reinterpret_cast<const uint8_t*>(bytes.constData()), static_cast<uintptr_t>(bytes.size()));
    return { { QStringLiteral("lines"), static_cast<int>(usage.lines) },
        { QStringLiteral("maxLines"), static_cast<int>(usage.max_lines) },
        { QStringLiteral("bytes"), bytes.size() },
        { QStringLiteral("maxBytes"), static_cast<int>(usage.max_bytes) },
        { QStringLiteral("valid"), usage.valid } };
}

void DosiModel::loadEarlier()
{
    if (!m_earlier || m_loadingEarlier || m_items.isEmpty())
        return;
    m_loadingEarlier = true;
    emit changed();
    const auto first = idOf(m_items.first());
    request(QStringLiteral("dosi.history"), { { QStringLiteral("before"), first } }, first);
}

void DosiModel::open(const QString& place, const QString& value)
{
    auto& desktop = m_workspace.m_desktop;
    if (place == QStringLiteral("terminal")) {
        if (const auto id = terminalId(value); !id.isEmpty())
            m_workspace.m_sessionActions.activate(id);
    } else if (place == QStringLiteral("project")) {
        if (const auto id = projectId(value); !id.isEmpty()) {
            desktop.setActiveView(DesktopStateModel::Projects);
            m_workspace.m_projects.open(id);
        }
    } else if (place == QStringLiteral("terminals")) {
        desktop.setActiveView(DesktopStateModel::Sessions);
    }
}

QVariantMap DosiModel::confirmedCanvas(const QVariantMap& item) const
{
    const auto body = bodyOf(item);
    const auto target = body.value(QStringLiteral("target")).toMap().value(QStringLiteral("canvas")).toMap();
    const auto key = target.value(QStringLiteral("key")).toString();
    const auto device = target.value(QStringLiteral("device")).toString();
    if (key.isEmpty() || body.value(QStringLiteral("action")) != QStringLiteral("show")
        || (device.isEmpty() && !item.value(QStringLiteral("computer")).toString().isEmpty()))
        return {};
    const auto* session = m_sessions.dosiCanvas(device);
    if (!session)
        return {};
    QVariantMap result { { QStringLiteral("canvasId"), session->id }, { QStringLiteral("computerId"), session->hostDeviceId },
        { QStringLiteral("key"), key } };
    if (key == QStringLiteral("browser") || key == QStringLiteral("screen"))
        return session->canvas.contains(key) ? result : QVariantMap {};
    if (body.value(QStringLiteral("status")) == QStringLiteral("done")) {
        for (const auto& entry : session->canvas.value(QStringLiteral("items")).toList()) {
            const auto file = entry.toMap();
            if (file.value(QStringLiteral("key")) == key && !file.value(QStringLiteral("missing")).toBool()) {
                result.insert(QStringLiteral("name"), file.value(QStringLiteral("name")));
                return result;
            }
        }
    }
    return {};
}

void DosiModel::show(const QString& itemId, const QString& sessionId, const QString& key)
{
    const auto found = std::ranges::find(m_items, itemId, idOf);
    if (found == m_items.end() || sessionId.isEmpty() || key.isEmpty() || !m_workspace.m_canvas)
        return;
    const auto chosen = confirmedCanvas(found->toMap());
    if (chosen.value(QStringLiteral("canvasId")).toString() != sessionId || chosen.value(QStringLiteral("key")).toString() != key)
        return;
    auto& desktop = m_workspace.m_desktop;
    desktop.setDosiCanvasComputer(chosen.value(QStringLiteral("computerId")).toString());
    m_workspace.m_canvas->reveal(sessionId, key);
    desktop.openDosi();
    desktop.setDosiCanvasShown(true);
}

QString DosiModel::terminalId(const QString& reference) const
{
    return idOf(referredEntry(m_sessions.sessions(), reference));
}

QString DosiModel::projectId(const QString& reference) const
{
    return idOf(referredEntry(m_workspace.m_projects.projects(), reference));
}

QString DosiModel::moodLabel(const QString& name)
{
    return DosiWords::mood(name);
}

void DosiModel::apply(const QString& type, const QJsonObject& event)
{
    if (type == QStringLiteral("dosi.snapshot"))
        applySnapshot(event.value(QStringLiteral("dosi")).toObject());
    else if (type == QStringLiteral("dosi.item"))
        upsert(event.value(QStringLiteral("item")).toObject().toVariantMap());
    else if (type == QStringLiteral("dosi.result") || type == QStringLiteral("dosi.error"))
        receive(event, type == QStringLiteral("dosi.result"));
}

void DosiModel::applySnapshot(const QJsonObject& dosi)
{
    const auto conversation = [](const QJsonObject& snapshot) {
        return snapshot.value(QStringLiteral("conversation")).toObject().value(QStringLiteral("id")).toString();
    };
    const auto previous = conversation(m_snapshot);
    const bool replaced = m_snapshot.isEmpty() || previous != conversation(dosi);
    const bool moved = m_snapshot.value(QStringLiteral("last")) != dosi.value(QStringLiteral("last"));
    m_snapshot = dosi;
    m_snapshot.remove(QStringLiteral("items"));
    for (auto* file : { &m_memory, &m_instructions }) {
        const auto problem = dosi.value(file->name() + QStringLiteral("Problem")).toString();
        if (std::exchange(file->m_problem, problem) != problem)
            emit file->changed();
    }
    if (moved)
        emit canvasChanged();
    m_workspace.m_desktop.setDosiOn(state() != QStringLiteral("off"));
    const auto items = dosi.value(QStringLiteral("items")).toArray().toVariantList();
    qsizetype start = -1;
    if (!replaced && dosi.value(QStringLiteral("earlier")).toBool() && !items.isEmpty()) {
        const auto first = idOf(items.first());
        for (qsizetype index = 0; index < m_items.size(); ++index) {
            if (idOf(m_items.at(index)) == first) {
                start = index;
                break;
            }
        }
    }
    if (start < 0) {
        m_items = items;
        m_earlier = dosi.value(QStringLiteral("earlier")).toBool();
    } else {
        m_items = m_items.mid(0, start) + items;
    }
    if (!m_primed && !conversation(dosi).isEmpty()) {
        m_primed = true;
        if (!busy() && !m_items.isEmpty())
            m_seenTurn = turnOf(m_items.last());
    }
    rebuild();
}

void DosiModel::upsert(const QVariantMap& item)
{
    const auto id = idOf(item);
    const auto found = std::find_if(m_items.rbegin(), m_items.rend(), [&](const QVariant& entry) { return idOf(entry) == id; });
    if (found == m_items.rend()) {
        m_items.append(item);
    } else {
        const bool grew = grows(found->toMap(), item);
        *found = item;
        if (grew && grow(item))
            return;
    }
    touch(item);
    rebuild();
}

bool DosiModel::grow(const QVariantMap& item)
{
    const auto id = idOf(item);
    for (auto i = m_thread.rowCount(); i-- > 0;) {
        auto row = m_thread.value(i).toMap();
        if (idOf(row) != id)
            continue;
        const auto kind = kindOf(item);
        if (row.value(QStringLiteral("kind")).toString() != kind)
            return false;
        const auto words = bodyOf(item).value(QStringLiteral("text")).toString();
        if (kind == QStringLiteral("text"))
            m_thread.show(id, words);
        row.insert(QStringLiteral("text"), words);
        m_thread.setValue(i, row);
        return true;
    }
    return false;
}

void DosiModel::showRows(const QVariantList& rows)
{
    QSet<QString> kept;
    QSet<QString> parts;
    for (const auto& value : rows) {
        const auto row = value.toMap();
        const auto id = idOf(row);
        const auto kind = row.value(QStringLiteral("kind")).toString();
        parts.insert(id);
        if (kind == QStringLiteral("text")) {
            kept.insert(id);
            m_thread.show(id, row.value(QStringLiteral("text")).toString());
        } else if (kind == QStringLiteral("work")) {
            for (const auto& part : { ".rail", ".thought", ".decisions", ".files" })
                parts.insert(id + QLatin1StringView(part));
            for (const auto& step : row.value(QStringLiteral("steps")).toList())
                parts.insert(idOf(step));
        }
    }
    m_thread.setValues(rows);
    m_thread.retain(kept);
    m_thread.closeAllBut(parts);
}

void DosiModel::touch(const QVariantMap& item)
{
    const auto content = bodyOf(item);
    const auto target = content.value(QStringLiteral("target")).toMap();
    if (content.value(QStringLiteral("kind")).toString() != QStringLiteral("tool")
        || target.value(QStringLiteral("kind")).toString() != QStringLiteral("terminal"))
        return;
    const auto session = terminalId(target.value(QStringLiteral("value")).toString());
    if (session.isEmpty())
        return;
    const auto id = idOf(item);
    auto current = m_touches.value(session).toMap();
    if (!m_touched.contains(id)) {
        if (m_touched.size() >= 512)
            m_touched.clear();
        m_touched.insert(id);
        current = { { QStringLiteral("count"), current.value(QStringLiteral("count")).toInt() + 1 }, { QStringLiteral("item"), id } };
    } else if (current.value(QStringLiteral("item")).toString() != id) {
        return;
    }
    static const QStringList shown { QStringLiteral("type"), QStringLiteral("press"), QStringLiteral("interrupt") };
    current.insert(QStringLiteral("said"), content.value(QStringLiteral("words")).toMap().value(QStringLiteral("said")));
    current.insert(QStringLiteral("running"), content.value(QStringLiteral("status")).toString() == QStringLiteral("running"));
    current.insert(QStringLiteral("shows"), shown.contains(content.value(QStringLiteral("action")).toString()));
    m_touches.insert(session, current);
    emit touchesChanged();
}

void DosiModel::receive(const QJsonObject& event, bool accepted)
{
    const auto pending = m_pending.take(event.value(QStringLiteral("requestId")).toString());
    if (pending.file) {
        pending.file->finish(event, pending.value);
        return;
    }
    const bool sent = pending.operation == QStringLiteral("dosi.send");
    if (sent && pending.value == writtenDraft && sending())
        finishSend(accepted);
    const auto history = pending.operation == QStringLiteral("dosi.history");
    if (history)
        m_loadingEarlier = false;
    if (!accepted) {
        if (history)
            emit changed();
        m_workspace.setError(event.value(QStringLiteral("message")).toString());
        return;
    }
    if (pending.operation == QStringLiteral("dosi.setup"))
        emit saved();
    if (!history)
        return;
    const auto page = event.value(QStringLiteral("page")).toObject();
    if (!m_items.isEmpty() && idOf(m_items.first()) == pending.value) {
        QSet<QString> known;
        for (const auto& item : std::as_const(m_items))
            known.insert(idOf(item));
        QVariantList earlier;
        for (const auto& value : page.value(QStringLiteral("items")).toArray()) {
            const auto item = value.toObject().toVariantMap();
            if (!known.contains(idOf(item)))
                earlier.append(item);
        }
        m_items = earlier + m_items;
        m_earlier = page.value(QStringLiteral("earlier")).toBool();
    }
    rebuild();
}

QString DosiModel::request(const QString& type, QJsonObject values, std::optional<QString> tracked, DosiFile* file)
{
    const auto id = m_workspace.sendRequest(type, std::move(values));
    if (!id.isEmpty() && tracked)
        m_pending.insert(id, { type, *tracked, file });
    return id;
}

void DosiModel::rebuild(bool alwaysNotify)
{
    auto nextRows = buildRows(QDateTime::currentDateTime());
    QVariantMap nextQuestions;
    for (const auto& item : std::as_const(m_items)) {
        const auto content = bodyOf(item);
        if (!openQuestion(content))
            continue;
        const auto session = terminalId(content.value(QStringLiteral("terminal")).toString());
        if (session.isEmpty())
            continue;
        nextQuestions.insert(session, QVariantMap { { QStringLiteral("item"), idOf(item) },
            { QStringLiteral("question"), content.value(QStringLiteral("question")).toString() },
            { QStringLiteral("options"), content.value(QStringLiteral("options")).toStringList() },
            { QStringLiteral("multiple"), content.value(QStringLiteral("multiple")).toBool() } });
    }
    const auto& desktop = m_workspace.m_desktop;
    const auto nextSeen = desktop.dosiOpen() && desktop.sidebarOpen() && !m_items.isEmpty()
        ? turnOf(m_items.last())
        : m_seenTurn;
    if (!alwaysNotify && nextRows == m_thread.values() && nextQuestions == m_terminalQuestions && nextSeen == m_seenTurn)
        return;
    showRows(nextRows);
    m_terminalQuestions = std::move(nextQuestions);
    m_seenTurn = nextSeen;
    emit changed();
}

void DosiModel::refreshSeen()
{
    const auto& desktop = m_workspace.m_desktop;
    if (!desktop.dosiOpen() || !desktop.sidebarOpen() || m_items.isEmpty() || m_seenTurn == turnOf(m_items.last()))
        return;
    m_seenTurn = turnOf(m_items.last());
    emit changed();
}

void DosiModel::reset()
{
    m_attachments.clear();
    m_attachments.endSend(false);
    m_sentWords.clear();
    m_pending.clear();
    m_draft.clear();
    m_snapshot = {};
    m_items.clear();
    showRows({});
    m_terminalQuestions.clear();
    m_touches.clear();
    m_touched.clear();
    m_instructions.clear();
    m_memory.clear();
    m_seenTurn.clear();
    m_primed = false;
    m_earlier = false;
    m_loadingEarlier = false;
    emit draftChanged();
    emit changed();
    emit touchesChanged();
}

}
