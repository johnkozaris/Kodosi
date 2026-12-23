#include "presentation/SessionCatalogModel.hpp"

#include "presentation/Agents.hpp"
#include "runtime/CommandSink.hpp"

#include <QCoreApplication>
#include <QJsonArray>
#include <QTimer>
#include <algorithm>

using namespace Qt::StringLiterals;

namespace kodosi {
namespace {
using Session = SessionCatalogModel::Session;

QString idOf(const QJsonValue& value)
{
    return value.isString() ? value.toString() : value["id"_L1].toString();
}

/// Those of a list that `ids` names, in that order, in the places that they had.
QJsonArray inOrder(QJsonArray list, const QStringList& ids)
{
    QJsonArray moved;
    for (const auto& id : ids) {
        if (const auto found = std::ranges::find(std::as_const(list), id, idOf); found != std::as_const(list).cend())
            moved.append(*found);
    }
    for (auto entry : list) {
        if (ids.contains(idOf(entry)))
            entry = moved.takeAt(0);
    }
    return list;
}

/// The list with these folders of a computer, or these sessions of a folder, in this order.
QJsonArray rearranged(QJsonArray computers, const QStringList& ids)
{
    for (auto entry : computers) {
        auto computer = entry.toObject();
        auto folders = inOrder(computer["folders"_L1].toArray(), ids);
        for (auto value : folders) {
            auto folder = value.toObject();
            folder["sessionIds"_L1] = inOrder(folder["sessionIds"_L1].toArray(), ids);
            value = folder;
        }
        computer["folders"_L1] = folders;
        entry = computer;
    }
    return computers;
}

QString withSlashes(QString path)
{
    const bool drive = path.size() > 2 && path.at(0).unicode() < 0x80 && path.at(0).isLetter()
        && path.at(1) == u':' && (path.at(2) == u'\\' || path.at(2) == u'/');
    if (drive || path.startsWith("\\\\"_L1))
        path.replace(u'\\', u'/');
    return path;
}

/// Both stand in the same places of the lists, under the same name.
bool standsAlike(const Session& a, const Session& b)
{
    return a.id == b.id && a.name == b.name && a.projectId == b.projectId && a.ownerUserId == b.ownerUserId && a.isOwner == b.isOwner
        && a.hidden == b.hidden && a.closing() == b.closing();
}

/// The ids of the sessions under what `key` says of them. Those without one are left out.
QVariantMap grouped(const QList<Session>& sessions, auto key)
{
    QHash<QString, QStringList> groups;
    for (const auto& session : sessions) {
        if (const auto group = key(session); !group.isEmpty())
            groups[group].append(session.id);
    }
    QVariantMap ids;
    for (const auto& [group, members] : groups.asKeyValueRange())
        ids.insert(group, members);
    return ids;
}
}

bool SessionFacts::take(const QVariantMap& fields)
{
    return std::exchange(m_fields, fields) != fields;
}

bool Session::local() const
{
    return kind == "local"_L1;
}
bool Session::blocked() const
{
    return connectionState == "blocked"_L1;
}
bool Session::closing() const
{
    return status == "closing"_L1;
}
bool Session::away() const
{
    return status == "offline"_L1;
}
bool Session::live() const
{
    return status == "running"_L1 || status == "reconnecting"_L1 || away();
}
bool Session::connected() const
{
    return live() && (local() || connectionState == "connected"_L1);
}
bool Session::canType() const
{
    return connected() && status == "running"_L1;
}
QString Session::computer() const
{
    if (!hostName.isEmpty())
        return hostName;
    return !ownerName.isEmpty() ? ownerName : QCoreApplication::translate("kodosi::SessionCatalogModel", "Remote computer");
}

SessionCatalogModel::SessionCatalogModel(CommandSink& commands, QObject* parent)
    : QObject(parent)
    , m_commands(commands)
{
    commands.hear("sessions.snapshot"_L1, this, [this](const QJsonObject& event) { receive(event); });
    commands.hear("session.file"_L1, this, [this](const QJsonObject& event) { receiveFile(event); });
    commands.hear("dosi.canvases"_L1, this, [this](const QJsonObject& event) {
        m_dosiCanvases.clear();
        for (const auto& entry : event["canvases"_L1].toArray())
            m_dosiCanvases.append(read(entry.toObject()));
        tellViews();
        emit dosiCanvasesChanged();
    });
}

QVariantList SessionCatalogModel::computers() const
{
    if (m_shown)
        return *m_shown;
    m_shown.emplace();
    for (const auto& listed : m_computers) {
        auto computer = listed.toObject().toVariantMap();
        const auto device = computer.value(u"deviceId"_s).toString();
        QVariantList folders;
        for (const auto& entry : listed["folders"_L1].toArray()) {
            auto folder = entry.toObject().toVariantMap();
            if (device.isEmpty())
                folder.insert(u"directory"_s, withSlashes(folder.value(u"directory"_s).toString()));
            folders.append(folder);
        }
        if (device.isEmpty())
            computer.insert(u"title"_s, tr("This computer"));
        computer.insert({ { u"id"_s, device.isEmpty() ? u"local"_s : device }, { u"folders"_s, folders } });
        m_shown->append(computer);
    }
    return *m_shown;
}

QVariantMap SessionCatalogModel::folder(const QString& id) const
{
    for (const auto& computer : computers()) {
        for (const auto& entry : computer.toMap().value(u"folders"_s).toList()) {
            if (auto folder = entry.toMap(); folder.value(u"id"_s) == id) {
                folder.insert(u"device"_s, computer.toMap().value(u"deviceId"_s));
                return folder;
            }
        }
    }
    return {};
}

QStringList SessionCatalogModel::ids() const
{
    QStringList ids;
    for (const auto& computer : m_computers) {
        for (const auto& folder : computer["folders"_L1].toArray()) {
            for (const auto& id : folder["sessionIds"_L1].toArray())
                ids.append(id.toString());
        }
    }
    return ids;
}

QVariantMap SessionCatalogModel::ofProject() const
{
    return grouped(m_sessions, [](const Session& session) { return session.closing() ? QString {} : session.projectId; });
}

QVariantMap SessionCatalogModel::ofFriend() const
{
    return grouped(m_sessions,
        [](const Session& session) { return session.isOwner || session.hidden || session.closing() ? QString {} : session.ownerUserId; });
}

SessionFacts* SessionCatalogModel::of(const QString& id)
{
    auto*& facts = m_facts[id];
    if (!facts) {
        facts = new SessionFacts(this);
        if (const auto* found = session(id))
            facts->take(found->fields);
    }
    return facts;
}

int SessionCatalogModel::localCount() const
{
    return static_cast<int>(std::ranges::count_if(m_sessions, &Session::local));
}

QVariantList SessionCatalogModel::dosiCanvases() const
{
    QVariantList canvases;
    for (const auto& session : m_dosiCanvases)
        canvases.append(session.fields);
    return canvases;
}

const Session* SessionCatalogModel::dosiCanvas(const QString& device) const
{
    const Session* match = nullptr;
    for (const auto& session : m_dosiCanvases) {
        if (!session.dosi || !session.isOwner || session.local() != device.isEmpty()
            || (!device.isEmpty() && session.hostDeviceId != device))
            continue;
        if (match)
            return nullptr;
        match = &session;
    }
    return match;
}

QList<const Session*> SessionCatalogModel::canvasOwners() const
{
    QList<const Session*> owners;
    for (const auto* held : { &m_sessions, &m_dosiCanvases }) {
        for (const auto& session : *held)
            owners.append(&session);
    }
    return owners;
}

const Session* SessionCatalogModel::session(const QString& id) const
{
    for (const auto* held : { &m_sessions, &m_dosiCanvases }) {
        if (const auto found = std::ranges::find(*held, id, &Session::id); found != held->cend())
            return &*found;
    }
    return nullptr;
}

QString SessionCatalogModel::ownRestart(const QString& id) const
{
    const auto found = std::ranges::find_if(
        m_sessions, [&](const Session& session) { return session.restoredFrom == id && session.isOwner; });
    return found == m_sessions.cend() ? QString {} : found->id;
}

QStringList SessionCatalogModel::visible() const
{
    auto ids = m_views.keys();
    ids.sort();
    return ids;
}

void SessionCatalogModel::setVisible(const QString& id, bool visible)
{
    const auto views = m_views.value(id) + (visible ? 1 : -1);
    if (views > 0)
        m_views.insert(id, views);
    else
        m_views.remove(id);
    if (views == (visible ? 1 : 0))
        emit visibleChanged();
}

void SessionCatalogModel::receiveFile(const QJsonObject& event)
{
    const auto id = event["sessionId"_L1].toString();
    if (!session(id))
        return;
    const auto state = event["state"_L1].toString();
    if (state == "failed"_L1) {
        m_sending.remove(id);
        emit sendingChanged();
        emit sendFailed(id, event["message"_L1].toString());
        return;
    }
    const bool arrived = state == "sent"_L1;
    const auto total = event["total"_L1].toDouble();
    const auto sent = arrived ? total : event["sent"_L1].toDouble();
    const QVariantMap file { { u"name"_s, event["name"_L1].toString() },
        { u"fraction"_s, total > 0 ? std::min(1.0, sent / total) : 0.0 }, { u"arrived"_s, arrived } };
    m_sending.insert(id, file);
    emit sendingChanged();
    if (arrived) {
        QTimer::singleShot(2000, this, [this, id, file] {
            if (m_sending.value(id) == file && m_sending.remove(id) > 0)
                emit sendingChanged();
        });
    }
}

QString SessionCatalogModel::signLabel(const QString& form)
{
    if (form == "hand"_L1)
        return tr("Needs your approval");
    if (form == "question"_L1)
        return tr("Needs your answer");
    if (form == "key"_L1)
        return tr("Needs you to sign in");
    if (form == "done"_L1)
        return tr("Done");
    if (form == "changed"_L1)
        return tr("New activity");
    return form == "failed"_L1 ? tr("Failed") : QString {};
}

QVariantMap SessionCatalogModel::signNamed(const QString& form)
{
    return { { u"sign"_s, form }, { u"signLabel"_s, signLabel(form) } };
}

QString SessionCatalogModel::folderName(const QString& path)
{
    const auto parts = withSlashes(path).split(u'/', Qt::SkipEmptyParts);
    return parts.isEmpty() ? path : parts.last();
}

QString SessionCatalogModel::placeLabel(const QJsonObject& place)
{
    const auto kind = place["kind"_L1].toString();
    const auto name = place["name"_L1].toString();
    if (kind == "container"_L1)
        return tr("In the container %1").arg(name);
    if (kind == "vm"_L1)
        return tr("In the virtual machine %1").arg(name);
    return kind.isEmpty() ? QString {} : tr("On %1").arg(name);
}

Session SessionCatalogModel::read(const QJsonObject& entry)
{
    const auto text = [&](QLatin1StringView key) { return entry[key].toString(); };
    const auto flag = [&](QLatin1StringView key) { return entry[key].toBool(); };
    Session session {
        .id = text("id"_L1),
        .incarnationId = text("incarnationId"_L1),
        .name = text("name"_L1),
        .kind = text("kind"_L1),
        .status = text("status"_L1),
        .connectionState = text("connectionState"_L1),
        .message = text("message"_L1),
        .program = text("program"_L1),
        .waiting = text("waiting"_L1),
        .attentionText = {},
        .workingDirectory = text("workingDir"_L1),
        .repositoryDirectory = text("repositoryDir"_L1),
        .ownerUserId = text("ownerUserId"_L1),
        .ownerName = text("ownerName"_L1),
        .hostDeviceId = text("hostDeviceId"_L1),
        .hostName = text("hostName"_L1),
        .projectId = text("projectId"_L1),
        .sharedWith = entry["sharedWith"_L1].toVariant().toStringList(),
        .restoredFrom = text("restoredFrom"_L1),
        .canvas = entry["canvas"_L1].toObject(),
        .entry = entry,
        .stalled = flag("stalled"_L1),
        .isOwner = flag("isOwner"_L1),
        .attention = flag("attention"_L1),
        .unread = flag("unread"_L1),
        .hidden = flag("hidden"_L1),
        .dosi = flag("dosi"_L1),
        .fields = {},
    };
    const auto report = entry["programStatus"_L1].toObject();
    QStringList words { report["title"_L1].toString(), report["message"_L1].toString() };
    words.removeAll(QString {});
    if (!session.waiting.isEmpty())
        session.attentionText = words.isEmpty() ? signLabel(text("sign"_L1)) : words.join(u": "_s);
    session.fields = fieldsOf(session, entry);
    return session;
}

QVariantMap SessionCatalogModel::fieldsOf(const Session& session, const QJsonObject& entry)
{
    const auto text = [&](QLatin1StringView key) { return entry[key].toString(); };
    const auto flag = [&](QLatin1StringView key) { return entry[key].toBool(); };
    const auto map = [&](QLatin1StringView key) { return entry[key].toObject().toVariantMap(); };
    const auto report = entry["programStatus"_L1].toObject();
    const auto context = entry["context"_L1].toObject();
    const auto place = context["place"_L1].toObject();
    const auto changes = entry["changes"_L1].toObject();
    const bool local = session.local();
    const bool away = !local && session.away();
    const bool working = flag("working"_L1);
    const bool stopped = flag("stopped"_L1);
    const auto trouble = session.blocked() ? tr("No access") : away ? tr("%1 is offline").arg(session.computer()) : QString {};
    const bool troubled = !trouble.isEmpty() || (session.connectionState == "offline"_L1 && !session.message.isEmpty());
    const bool reports = !troubled && session.connectionState != "connecting"_L1 && session.status == "running"_L1
        && Agents::knows(session.program);
    const auto sign = text("sign"_L1);
    const auto face = text("face"_L1);
    const auto shownFace = entry["shownFace"_L1].toString(u"terminal"_s);
    // The app reads the revision of a controlled window itself, and it changes too often for a new list.
    auto canvas = session.canvas.toVariantMap();
    const bool desktop = canvas.remove(u"desktopRevision"_s) > 0;
    return { { u"id"_s, session.id }, { u"incarnationId"_s, session.incarnationId }, { u"name"_s, session.name },
        { u"kind"_s, session.kind }, { u"status"_s, session.status }, { u"message"_s, session.message },
        { u"connectionState"_s, session.connectionState }, { u"isOwner"_s, session.isOwner }, { u"hidden"_s, session.hidden },
        { u"dosi"_s, session.dosi }, { u"stalled"_s, !local && session.stalled }, { u"direct"_s, !local && flag("direct"_L1) },
        { u"noAccess"_s, session.blocked() }, { u"away"_s, away }, { u"trouble"_s, trouble }, { u"troubled"_s, troubled },
        { u"activity"_s, text("activity"_L1) }, { u"summary"_s, reports ? text("activity"_L1) : QString {} },
        { u"working"_s, working }, { u"progress"_s, working ? report["progress"_L1].toInt(-1) : -1 },
        { u"sign"_s, sign }, { u"signLabel"_s, signLabel(sign) }, { u"waiting"_s, session.waiting },
        { u"needsYou"_s, flag("needsYou"_L1) },
        { u"stopped"_s, stopped }, { u"offersContinue"_s, stopped && session.canType() && !working },
        { u"hostLabel"_s, local ? tr("This computer") : session.computer() },
        { u"hostDeviceId"_s, local ? QString {} : session.hostDeviceId }, { u"computerId"_s, session.hostDeviceId },
        { u"ownerUserId"_s, session.ownerUserId }, { u"ownerName"_s, session.ownerName },
        { u"projectId"_s, session.projectId }, { u"projectName"_s, text("projectName"_L1) },
        { u"sharedWith"_s, session.sharedWith }, { u"connectedUsers"_s, entry["connectedUsers"_L1].toVariant().toStringList() },
        { u"joined"_s, map("joined"_L1) },
        { u"folderName"_s, folderName(session.workingDirectory) }, { u"displayDirectory"_s, session.workingDirectory },
        { u"workingDirectory"_s, local ? withSlashes(session.workingDirectory) : QString {} },
        { u"placeKind"_s, place["kind"_L1].toString() }, { u"placeName"_s, place["name"_L1].toString() },
        { u"placeLabel"_s, placeLabel(place) }, { u"root"_s, context["root"_L1].toBool() },
        { u"program"_s, session.program }, { u"programAccount"_s, entry["programAccount"_L1].toInt(-1) },
        { u"programOutside"_s, local && flag("programOutside"_L1) },
        { u"programNote"_s, local && face.isEmpty() ? text("programNote"_L1) : QString {} },
        { u"programSettings"_s, map("programSettings"_L1) }, { u"programLive"_s, map("programLive"_L1) },
        { u"programPending"_s, map("programPending"_L1) }, { u"look"_s, entry["look"_L1].toString(u"dark"_s) },
        { u"face"_s, face }, { u"shownFace"_s, shownFace }, { u"canSwitchFace"_s, !face.isEmpty() || shownFace == "chat"_L1 },
        { u"startingChat"_s, flag("startingChat"_L1) }, { u"helpers"_s, entry["helpers"_L1].toInt() },
        { u"added"_s, changes["added"_L1].toInteger(-1) }, { u"removed"_s, changes["removed"_L1].toInteger(-1) },
        { u"canControl"_s, session.canType() }, { u"canClose"_s, session.canType() || away },
        { u"showsScreen"_s, flag("showsScreen"_L1) }, { u"hasDesktopRun"_s, desktop },
        { u"canvas"_s, canvas.isEmpty() ? QVariant {} : QVariant(canvas) } };
}

void SessionCatalogModel::receive(const QJsonObject& event)
{
    QList<Session> next;
    for (const auto& value : event["sessions"_L1].toArray()) {
        const auto entry = value.toObject();
        const auto* before = session(idOf(value));
        next.append(before && before->entry == entry ? *before : read(entry));
    }
    auto computers = event["computers"_L1].toArray();
    if (!m_arrangement.isEmpty())
        computers = rearranged(computers, m_arrangement);
    QStringList attention;
    QStringList unseen;
    for (const auto& entry : std::as_const(next)) {
        if (entry.attention)
            attention.append(entry.id);
        if (entry.attention || entry.unread)
            unseen.append(entry.id);
    }
    const bool attentionMoved = attention != m_attention || unseen != m_unseen;
    const bool same = computers == m_computers && std::ranges::equal(m_sessions, next, standsAlike);
    const auto counted = m_sessions.size();
    m_sessions = std::move(next);
    m_computers = computers;
    m_complete = event["complete"_L1].toBool();
    if (!same) {
        m_shown.reset();
        emit arranged();
    }
    tellViews();
    if (attentionMoved) {
        m_attention = std::move(attention);
        m_unseen = std::move(unseen);
        emit attentionChanged();
    }
    if (m_sessions.size() != counted)
        emit countChanged();
    if (m_complete)
        setListed(true);
    emit received();
}

void SessionCatalogModel::arrange(const QString& folder, const QStringList& ids)
{
    arrange("session.arrange"_L1, { { u"folderId"_s, folder }, { u"sessionIds"_s, QJsonArray::fromStringList(ids) } }, ids);
}

void SessionCatalogModel::arrangeFolders(const QStringList& ids)
{
    arrange("session.arrangeFolders"_L1, { { u"folderIds"_s, QJsonArray::fromStringList(ids) } }, ids);
}

void SessionCatalogModel::arrange(QLatin1StringView operation, QJsonObject fields, const QStringList& ids)
{
    const auto before = m_computers;
    m_arrangement = ids;
    m_computers = rearranged(before, ids);
    m_shown.reset();
    emit arranged();
    m_commands.ask(operation, std::move(fields), this, [this, ids, before](const CommandSink::Answer& answer) {
        if (m_arrangement != ids)
            return;
        m_arrangement.clear();
        if (answer)
            return;
        m_computers = before;
        m_shown.reset();
        emit arranged();
        m_commands.report(answer.error());
    });
}

void SessionCatalogModel::tellViews()
{
    QList<SessionFacts*> changed;
    for (const auto& [id, facts] : m_facts.asKeyValueRange()) {
        const auto* found = session(id);
        if (facts->take(found ? found->fields : QVariantMap {}))
            changed.append(facts);
    }
    for (auto* facts : std::as_const(changed))
        emit facts->changed();
}

void SessionCatalogModel::reset()
{
    m_sessions.clear();
    m_computers = {};
    m_arrangement.clear();
    m_dosiCanvases.clear();
    m_sending.clear();
    m_views.clear();
    m_attention.clear();
    m_unseen.clear();
    m_complete = false;
    setListed(false);
    m_shown.reset();
    emit arranged();
    tellViews();
    emit forgotten();
    emit sendingChanged();
    emit visibleChanged();
    emit attentionChanged();
    emit dosiCanvasesChanged();
    emit countChanged();
}

void SessionCatalogModel::setListed(bool listed)
{
    if (std::exchange(m_listed, listed) != listed)
        emit listedChanged();
}
}
