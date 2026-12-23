#include "presentation/SessionCatalogModel.hpp"

#include "presentation/Agents.hpp"
#include "runtime/CommandSink.hpp"

#include <QCollator>
#include <QCoreApplication>
#include <QJsonArray>
#include <QSet>
#include <QTimer>
#include <QUuid>
#include <algorithm>
#include <limits>
#include <tuple>

using namespace Qt::StringLiterals;

namespace kodosi {
namespace {
using Session = SessionCatalogModel::Session;

QList<Session> arranged(QList<Session> sessions, const QStringList& ids)
{
    QList<Session> moved;
    for (const auto& id : ids) {
        if (const auto found = std::ranges::find(sessions, id, &Session::id); found != sessions.end())
            moved.append(*found);
    }
    auto next = moved.begin();
    for (auto& session : sessions) {
        if (ids.contains(session.id))
            session = std::move(*next++);
    }
    return sessions;
}

QString withSlashes(QString path)
{
    const bool drive = path.size() > 2 && path.at(0).unicode() < 0x80 && path.at(0).isLetter()
        && path.at(1) == u':' && (path.at(2) == u'\\' || path.at(2) == u'/');
    if (drive || path.startsWith("\\\\"_L1))
        path.replace(u'\\', u'/');
    return path;
}

QVariantList fieldsOfAll(const QList<Session>& sessions, auto shown)
{
    QVariantList fields;
    for (const auto& session : sessions) {
        if (shown(session))
            fields.append(session.fields);
    }
    return fields;
}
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
        emit dosiCanvasesChanged();
    });
}

QVariantList SessionCatalogModel::folderGroups() const
{
    if (m_groups)
        return *m_groups;
    enum class Place { Here, Mine, Friend };
    struct Folder {
        Place place = Place::Here;
        QString computer;
        QString title;
        QVariantMap group;
    };
    QHash<QString, Folder> folders;
    QHash<QString, QSet<QString>> friendComputers;
    for (const auto& session : m_sessions) {
        if (session.hidden || session.closing())
            continue;
        const bool local = session.local();
        const bool friends = !local && !session.isOwner;
        const auto computer = local ? u"local"_s : !session.hostDeviceId.isEmpty() ? session.hostDeviceId : session.ownerUserId;
        if (friends)
            friendComputers[session.ownerUserId].insert(computer);
        const auto directory = !session.repositoryDirectory.isEmpty() ? session.repositoryDirectory : session.workingDirectory;
        const auto name = directory.isEmpty() ? QString {} : folderName(directory);
        auto& entry = folders[computer + u'\n' + directory];
        auto& group = entry.group;
        entry.place = local ? Place::Here : friends ? Place::Friend : Place::Mine;
        entry.computer = computer;
        group.insert({ { u"key"_s, computer + u':' + directory }, { u"computer"_s, computer }, { u"name"_s, name },
            { u"folder"_s, !name.isEmpty() }, { u"directory"_s, local ? withSlashes(directory) : directory },
            { u"offline"_s, !local && session.away() && group.value(u"offline"_s, true).toBool() },
            { u"host"_s, local ? QString {} : session.hostName },
            { u"computerId"_s, local || friends ? QString {} : session.hostDeviceId },
            { u"owner"_s, !friends ? QString {} : session.ownerName.isEmpty() ? tr("Shared") : session.ownerName },
            { u"ownerUserId"_s, friends ? session.ownerUserId : QString {} } });
        if (local && session.repository)
            group.insert(u"repository"_s, true);
        const auto like = group.value(u"like"_s).toString();
        if (!session.program.isEmpty() && (like.isEmpty() || QUuid(like) < QUuid(session.id)))
            group.insert({ { u"like"_s, session.id }, { u"likeAgent"_s, session.program } });
        group.insert(u"sessions"_s, group.value(u"sessions"_s).toList() << session.fields);
    }
    QHash<QString, bool> computerOffline;
    for (const auto& entry : std::as_const(folders)) {
        const bool offline = entry.place != Place::Here && entry.group.value(u"offline"_s).toBool();
        computerOffline.insert(entry.computer, computerOffline.value(entry.computer, true) && offline);
    }
    QList<Folder> sorted;
    for (auto& entry : folders) {
        auto& group = entry.group;
        const auto owner = group.value(u"owner"_s).toString();
        const auto host = group.value(u"host"_s).toString();
        const bool several = friendComputers.value(group.value(u"ownerUserId"_s).toString()).size() > 1;
        entry.title = entry.place == Place::Here ? tr("This computer")
            : entry.place == Place::Mine ? (host.isEmpty() ? tr("Remote computer") : host)
            : several && !host.isEmpty() ? tr("%1 · %2").arg(owner, host) : owner;
        group.insert({ { u"computerTitle"_s, entry.title }, { u"computerOffline"_s, computerOffline.value(entry.computer) },
            { u"canStart"_s, group.value(u"folder"_s).toBool() && entry.place != Place::Friend && !group.value(u"offline"_s).toBool() } });
        sorted.append(entry);
    }
    QCollator collator;
    collator.setCaseSensitivity(Qt::CaseInsensitive);
    std::ranges::sort(sorted, [this, &collator](const Folder& a, const Folder& b) {
        if (a.place != b.place)
            return a.place < b.place;
        if (const auto order = collator.compare(a.title, b.title); order != 0)
            return order < 0;
        const auto rest = [this](const Folder& folder) {
            const bool named = folder.group.value(u"folder"_s).toBool();
            const auto rank = named ? m_folderOrder.indexOf(folder.group.value(u"key"_s).toString()) : -1;
            return std::tuple(folder.computer, named ? 0 : 1, rank < 0 ? std::numeric_limits<qsizetype>::max() : rank,
                folder.group.value(u"directory"_s).toString());
        };
        return rest(a) < rest(b);
    });
    m_groups.emplace();
    for (const auto& entry : std::as_const(sorted))
        m_groups->append(entry.group);
    return *m_groups;
}

QVariantList SessionCatalogModel::sessions() const
{
    return fieldsOfAll(m_sessions, [](const Session&) { return true; });
}

QVariantList SessionCatalogModel::listedSessions() const
{
    return fieldsOfAll(m_sessions, [](const Session& session) { return !session.hidden && !session.closing(); });
}

QVariantList SessionCatalogModel::dosiCanvases() const
{
    return fieldsOfAll(m_dosiCanvases, [](const Session&) { return true; });
}

void SessionCatalogModel::setFolderOrder(const QStringList& order)
{
    if (m_folderOrder == order)
        return;
    m_folderOrder = order;
    publish();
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

QVariantMap SessionCatalogModel::presentationForSession(const QString& id) const
{
    const auto* found = session(id);
    return found ? found->fields : QVariantMap {};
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

QString SessionCatalogModel::sign(const QString& waiting, const QJsonObject& report)
{
    if (waiting == "done"_L1)
        return waiting;
    if (waiting == "error"_L1)
        return u"failed"_s;
    if (waiting != "blocked"_L1)
        return {};
    const auto kind = report["kind"_L1].toString();
    return kind == "question"_L1 ? kind : kind == "auth"_L1 ? u"key"_s : u"hand"_s;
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
    return form == "failed"_L1 ? tr("Failed") : QString {};
}

QVariantMap SessionCatalogModel::signNamed(const QString& form)
{
    return { { u"sign"_s, form }, { u"signLabel"_s, signLabel(form) }, { u"asks"_s, true } };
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
        .repository = flag("repository"_L1),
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
        session.attentionText = words.isEmpty() ? signLabel(sign(session.waiting, report)) : words.join(u": "_s);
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
    const auto form = sign(session.waiting, report);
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
        { u"sign"_s, form }, { u"signLabel"_s, signLabel(form) }, { u"asks"_s, session.waiting == "blocked"_L1 },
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
    for (const auto& entry : event["sessions"_L1].toArray())
        next.append(read(entry.toObject()));
    if (!m_arrangement.isEmpty())
        next = arranged(std::move(next), m_arrangement);
    QStringList attention;
    QStringList unseen;
    QStringList hidden;
    for (const auto& entry : std::as_const(next)) {
        if (entry.attention)
            attention.append(entry.id);
        if (entry.attention || entry.unread)
            unseen.append(entry.id);
        if (const auto* before = session(entry.id); entry.hidden && before && !before->hidden)
            hidden.append(entry.id);
    }
    const bool attentionMoved = attention != m_attention || unseen != m_unseen;
    const bool same = m_state == Loaded && std::ranges::equal(m_sessions, next, [](const Session& left, const Session& right) {
        return left.repository == right.repository && left.repositoryDirectory == right.repositoryDirectory
            && left.fields == right.fields;
    });
    const auto counted = m_sessions.size();
    m_sessions = std::move(next);
    if (!same)
        publish();
    if (attentionMoved) {
        m_attention = std::move(attention);
        m_unseen = std::move(unseen);
        emit attentionChanged();
    }
    if (m_sessions.size() != counted)
        emit countChanged();
    setState(Loaded);
    emit authoritativeSnapshotApplied();
    if (!hidden.isEmpty())
        emit sessionsHidden(hidden);
}

void SessionCatalogModel::arrange(const QStringList& ids)
{
    m_arrangedFrom.clear();
    for (const auto& session : std::as_const(m_sessions)) {
        if (ids.contains(session.id))
            m_arrangedFrom.append(session.id);
    }
    m_arrangement = ids;
    reorder(ids);
    m_commands.forget(this, "session.arrange"_L1);
    m_commands.ask("session.arrange"_L1, { { u"sessionIds"_s, QJsonArray::fromStringList(ids) } }, this,
        [this](const CommandSink::Answer& answer) {
            m_arrangement.clear();
            if (answer)
                return;
            if (!answer.error().unknown())
                reorder(m_arrangedFrom);
            m_commands.report(answer.error());
        });
}

void SessionCatalogModel::reorder(const QStringList& ids)
{
    if (m_state != Loaded)
        return;
    m_sessions = arranged(std::move(m_sessions), ids);
    publish();
}

void SessionCatalogModel::publish()
{
    m_groups.reset();
    emit changed();
}

void SessionCatalogModel::reset()
{
    m_sessions.clear();
    m_dosiCanvases.clear();
    m_sending.clear();
    m_views.clear();
    m_attention.clear();
    m_unseen.clear();
    setState(Loading);
    publish();
    emit sendingChanged();
    emit visibleChanged();
    emit attentionChanged();
    emit dosiCanvasesChanged();
    emit countChanged();
}

void SessionCatalogModel::refresh()
{
    setState(Loading);
    m_commands.ask("session.list"_L1, {}, this, [this](const CommandSink::Answer& answer) {
        if (!answer && !answer.error().renewed())
            setState(Failed, answer.error().message);
    });
}

void SessionCatalogModel::setState(AuthorityState state, const QString& error)
{
    if (std::exchange(m_state, state) == state && m_error == error)
        return;
    m_error = error;
    emit authorityStateChanged();
}
}
