#include "presentation/SessionCatalogModel.hpp"

#include "presentation/DesktopSettings.hpp"

#include <QCollator>
#include <QHash>
#include <QJsonArray>
#include <QSet>
#include <QTimer>
#include <QUuid>
#include <algorithm>
#include <limits>
#include <tuple>
#include <vector>

using namespace Qt::StringLiterals;

namespace kodosi {
namespace {
QVector<SessionCatalogModel::Session> arranged(QVector<SessionCatalogModel::Session> sessions, const QStringList& ids)
{
    const QSet<QString> wanted(ids.cbegin(), ids.cend());
    QHash<QString, SessionCatalogModel::Session> moved;
    for (const auto& session : std::as_const(sessions)) {
        if (wanted.contains(session.id))
            moved.insert(session.id, session);
    }
    QVector<SessionCatalogModel::Session> order;
    for (const auto& id : ids) {
        if (moved.contains(id))
            order.append(moved.take(id));
    }
    auto next = order.cbegin();
    for (auto& session : sessions) {
        if (wanted.contains(session.id))
            session = *next++;
    }
    return sessions;
}
QString withSlashes(QString path)
{
    const bool drive = path.size() > 2 && path.at(0).unicode() < 0x80 && path.at(0).isLetter()
        && path.at(1) == u':' && (path.at(2) == u'\\' || path.at(2) == u'/');
    if (drive || path.startsWith(QStringLiteral("\\\\")))
        path.replace(u'\\', u'/');
    return path;
}
}

SessionCatalogModel::SessionCatalogModel(QObject* parent)
    : QObject(parent)
{
}
QVariantList SessionCatalogModel::folderGroups() const
{
    if (m_groupsCache)
        return *m_groupsCache;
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
        if (session.hidden || session.status == QStringLiteral("closing"))
            continue;
        const auto local = session.kind == QStringLiteral("local");
        const bool friends = !local && !session.isOwner;
        const auto computer = local ? QStringLiteral("local")
            : !session.hostDeviceId.isEmpty() ? session.hostDeviceId : session.ownerUserId;
        if (friends)
            friendComputers[session.ownerUserId].insert(computer);
        const auto groupDir = !session.repositoryDirectory.isEmpty() ? session.repositoryDirectory : session.workingDirectory;
        auto& entry = folders[computer + QLatin1Char('\n') + groupDir];
        auto& group = entry.group;
        const bool away = presentation(session).away && !local;
        const auto folder = groupDir.isEmpty() ? QString {} : folderName(groupDir);
        entry.place = local ? Place::Here : friends ? Place::Friend : Place::Mine;
        entry.computer = computer;
        group.insert(QStringLiteral("offline"), away && group.value(QStringLiteral("offline"), true).toBool());
        group.insert(QStringLiteral("key"), computer + QLatin1Char(':') + groupDir);
        group.insert(QStringLiteral("computer"), computer);
        group.insert(QStringLiteral("name"), folder);
        group.insert(QStringLiteral("folder"), !folder.isEmpty());
        group.insert(QStringLiteral("directory"), local ? withSlashes(groupDir) : groupDir);
        group.insert(QStringLiteral("host"), local ? QString {} : session.hostName);
        group.insert(QStringLiteral("computerId"), local || friends ? QString {} : session.hostDeviceId);
        group.insert(QStringLiteral("owner"),
            !friends ? QString {} : session.ownerName.isEmpty() ? tr("Shared") : session.ownerName);
        group.insert(QStringLiteral("ownerUserId"), friends ? session.ownerUserId : QString {});
        if (local && session.repository)
            group.insert(QStringLiteral("repository"), true);
        const auto like = group.value(QStringLiteral("like")).toString();
        if (!session.program.isEmpty() && (like.isEmpty() || QUuid(like) < QUuid(session.id))) {
            group.insert(QStringLiteral("like"), session.id);
            group.insert(QStringLiteral("likeAgent"), session.program);
        }
        auto entries = group.value(QStringLiteral("sessions")).toList();
        entries.append(fields(session));
        group.insert(QStringLiteral("sessions"), entries);
    }
    QHash<QString, bool> computerOffline;
    for (const auto& entry : std::as_const(folders)) {
        const bool offline = entry.place != Place::Here && entry.group.value(QStringLiteral("offline")).toBool();
        computerOffline.insert(entry.computer, computerOffline.value(entry.computer, true) && offline);
    }
    std::vector<Folder> sorted;
    for (auto& entry : folders) {
        auto& group = entry.group;
        const auto owner = group.value(QStringLiteral("owner")).toString();
        const auto host = group.value(QStringLiteral("host")).toString();
        const bool several = friendComputers.value(group.value(QStringLiteral("ownerUserId")).toString()).size() > 1;
        entry.title = entry.place == Place::Here ? tr("This computer")
            : entry.place == Place::Mine ? (host.isEmpty() ? tr("Remote computer") : host)
            : several && !host.isEmpty() ? tr("%1 · %2").arg(owner, host) : owner;
        group.insert(QStringLiteral("computerTitle"), entry.title);
        group.insert(QStringLiteral("computerOffline"), computerOffline.value(entry.computer));
        group.insert(QStringLiteral("canStart"), group.value(QStringLiteral("folder")).toBool()
            && entry.place != Place::Friend && !group.value(QStringLiteral("offline")).toBool());
        sorted.push_back(entry);
    }
    QHash<QString, int> folderRank;
    for (int index = 0; index < m_folderOrder.size(); ++index) {
        if (!folderRank.contains(m_folderOrder.at(index)))
            folderRank.insert(m_folderOrder.at(index), index);
    }
    QCollator collator;
    collator.setCaseSensitivity(Qt::CaseInsensitive);
    std::ranges::sort(sorted, [&collator, &folderRank](const Folder& a, const Folder& b) {
        if (a.place != b.place)
            return a.place < b.place;
        if (const auto order = collator.compare(a.title, b.title); order != 0)
            return order < 0;
        const auto rest = [&folderRank](const Folder& folder) {
            const bool named = folder.group.value(QStringLiteral("folder")).toBool();
            const auto key = folder.group.value(QStringLiteral("key")).toString();
            const int rank = named ? folderRank.value(key, std::numeric_limits<int>::max()) : std::numeric_limits<int>::max();
            return std::tuple(folder.computer, named ? 0 : 1, rank, folder.group.value(QStringLiteral("directory")).toString());
        };
        return rest(a) < rest(b);
    });
    QVariantList result;
    for (const auto& entry : sorted)
        result.append(entry.group);
    m_groupsCache = result;
    return result;
}

QVariantList SessionCatalogModel::sessions() const
{
    if (m_sessionsCache)
        return *m_sessionsCache;
    QVariantList result;
    for (const auto& session : m_sessions) result.append(fields(session));
    m_sessionsCache = result;
    return result;
}

void SessionCatalogModel::setFolderOrder(const QStringList& order)
{
    if (m_folderOrder == order)
        return;
    m_folderOrder = order;
    publish();
}

QVariantList SessionCatalogModel::listedSessions() const
{
    if (m_listedCache)
        return *m_listedCache;
    QVariantList result;
    for (const auto& session : m_sessions) {
        if (!session.hidden && session.status != QStringLiteral("closing"))
            result.append(fields(session));
    }
    m_listedCache = result;
    return result;
}

QVariantList SessionCatalogModel::dosiCanvases() const
{
    QVariantList result;
    for (const auto& canvas : m_dosiCanvases) result.append(fields(canvas));
    return result;
}

const SessionCatalogModel::Session* SessionCatalogModel::dosiCanvas(const QString& device) const
{
    const Session* match = nullptr;
    for (const auto& session : m_dosiCanvases) {
        const bool local = session.kind == QStringLiteral("local");
        if (!session.dosi || !session.isOwner || (device.isEmpty() ? !local : local || session.hostDeviceId != device))
            continue;
        if (match)
            return nullptr;
        match = &session;
    }
    return match;
}

QStringList SessionCatalogModel::canvasOwners() const
{
    QStringList ids;
    for (const auto& session : m_sessions) ids.append(session.id);
    for (const auto& canvas : m_dosiCanvases) ids.append(canvas.id);
    return ids;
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

bool SessionCatalogModel::waiting(const QString& id) const
{
    const auto found = session(id);
    return found && !found->waiting.isEmpty();
}

QString SessionCatalogModel::attentionText(const QString& id) const
{
    const auto found = session(id);
    if (!found || found->waiting.isEmpty())
        return {};
    const auto words = report(*found);
    return words.isEmpty() ? signLabel(sign(*found)) : words;
}

void SessionCatalogModel::receiveFile(const QJsonObject& event)
{
    const auto id = event.value(QStringLiteral("sessionId")).toString();
    if (!session(id))
        return;
    const auto state = event.value(QStringLiteral("state")).toString();
    if (state == QStringLiteral("failed")) {
        m_sending.remove(id);
        emit sendingChanged();
        emit sendFailed(id, event.value(QStringLiteral("message")).toString());
        return;
    }
    const auto total = event.value(QStringLiteral("total")).toDouble();
    const auto sent = state == QStringLiteral("sent") ? total : event.value(QStringLiteral("sent")).toDouble();
    const QVariantMap file { { QStringLiteral("name"), event.value(QStringLiteral("name")).toString() },
        { QStringLiteral("fraction"), total > 0 ? std::min(1.0, sent / total) : 0.0 },
        { QStringLiteral("arrived"), state == QStringLiteral("sent") } };
    m_sending.insert(id, file);
    emit sendingChanged();
    if (state == QStringLiteral("sent")) {
        QTimer::singleShot(2000, this, [this, id, file] {
            if (m_sending.value(id) == file && m_sending.remove(id) > 0)
                emit sendingChanged();
        });
    }
}

QString SessionCatalogModel::sign(const Session& session)
{
    const auto& state = session.waiting;
    if (state == QStringLiteral("done"))
        return state;
    if (state == QStringLiteral("error"))
        return QStringLiteral("failed");
    if (state != QStringLiteral("blocked"))
        return {};
    if (session.programKind == QStringLiteral("question"))
        return QStringLiteral("question");
    return session.programKind == QStringLiteral("auth") ? QStringLiteral("key") : QStringLiteral("hand");
}

QString SessionCatalogModel::signLabel(const QString& form)
{
    if (form == QStringLiteral("hand"))
        return tr("Needs your approval");
    if (form == QStringLiteral("question"))
        return tr("Needs your answer");
    if (form == QStringLiteral("key"))
        return tr("Needs you to sign in");
    if (form == QStringLiteral("done"))
        return tr("Done");
    return form == QStringLiteral("failed") ? tr("Failed") : QString {};
}

QVariantMap SessionCatalogModel::signNamed(const QString& form)
{
    return { { QStringLiteral("sign"), form }, { QStringLiteral("signLabel"), signLabel(form) }, { QStringLiteral("asks"), true } };
}

QString SessionCatalogModel::report(const Session& session)
{
    QStringList parts;
    for (const auto& part : { session.programTitle, session.programMessage }) {
        if (!part.isEmpty())
            parts.append(part);
    }
    return parts.join(QStringLiteral(": "));
}

QString SessionCatalogModel::folderName(const QString& path)
{
    const auto parts = withSlashes(path).split(u'/', Qt::SkipEmptyParts);
    return parts.isEmpty() ? path : parts.last();
}

QString SessionCatalogModel::computerOf(const Session& session)
{
    if (!session.hostName.isEmpty())
        return session.hostName;
    return !session.ownerName.isEmpty() ? session.ownerName : tr("Remote computer");
}

std::optional<SessionCatalogModel::Session> SessionCatalogModel::session(const QString& id) const
{
    for (const auto* held : { &m_sessions, &m_dosiCanvases }) {
        const auto found = std::find_if(held->cbegin(), held->cend(), [&](const auto& s) { return s.id == id; });
        if (found != held->cend())
            return *found;
    }
    return std::nullopt;
}
std::optional<QString> SessionCatalogModel::ownRestart(const QString& id) const
{
    const auto found = std::find_if(m_sessions.cbegin(), m_sessions.cend(),
        [&](const auto& s) { return s.restoredFrom == id && s.isOwner; });
    return found == m_sessions.cend() ? std::nullopt : std::optional(found->id);
}
bool SessionCatalogModel::containsSession(const QString& id) const
{
    return session(id).has_value();
}
std::optional<QString> SessionCatalogModel::incarnationForSession(const QString& id) const
{
    const auto s = session(id);
    return s ? std::optional(s->incarnationId) : std::nullopt;
}
SessionCatalogModel::PresentationSession SessionCatalogModel::presentation(const Session& s)
{
    const bool local = s.kind == QStringLiteral("local");
    const bool blocked = s.connectionState == QStringLiteral("blocked");
    const bool away = s.status == QStringLiteral("offline");
    const bool live = s.status == QStringLiteral("running")
        || s.status == QStringLiteral("reconnecting") || away;
    const bool ready = live && (local || s.connectionState == QStringLiteral("connected")) && !blocked;
    const bool closing = s.status == QStringLiteral("closing");
    return { s.id, s.kind, !blocked, !blocked && !closing, !local && !blocked && live, ready,
        ready && s.status == QStringLiteral("running"), away };
}
std::optional<SessionCatalogModel::PresentationSession> SessionCatalogModel::presentationSession(
    const QString& id) const
{
    const auto s = session(id);
    return s ? std::optional(presentation(*s)) : std::nullopt;
}
QVariantMap SessionCatalogModel::presentationForSession(const QString& id) const
{
    const auto s = session(id);
    return s ? fields(*s) : QVariantMap {};
}
QString SessionCatalogModel::placeLabel(const Session& session)
{
    if (session.placeKind == QStringLiteral("container"))
        return tr("In the container %1").arg(session.placeName);
    if (session.placeKind == QStringLiteral("vm"))
        return tr("In the virtual machine %1").arg(session.placeName);
    return session.placeKind.isEmpty() ? QString {} : tr("On %1").arg(session.placeName);
}
QVariantMap SessionCatalogModel::fields(const Session& session) const
{
    const auto* s = &session;
    const auto p = presentation(session);
    const bool local = s->kind == QStringLiteral("local");
    const bool noAccess = !p.canAttach;
    const auto trouble = noAccess ? tr("No access") : !local && p.away ? tr("%1 is offline").arg(computerOf(*s)) : QString {};
    const bool troubled = !trouble.isEmpty() || (s->connectionState == QStringLiteral("offline") && !s->message.isEmpty());
    const bool reports = !troubled && s->connectionState != QStringLiteral("connecting") && s->status == QStringLiteral("running")
        && DesktopSettings::agentOf(s->program) != QStringLiteral("shell");
    auto canvas = s->canvas;
    const bool desktop = canvas.contains(QStringLiteral("desktopRevision"));
    if (desktop)
        canvas.remove(QStringLiteral("desktopRevision"));
    return { { QStringLiteral("id"), s->id }, { QStringLiteral("incarnationId"), s->incarnationId }, { QStringLiteral("name"), s->name },
        { QStringLiteral("activity"), s->activity }, { QStringLiteral("summary"), reports ? s->activity : QString {} },
        { QStringLiteral("working"), s->working },
        { QStringLiteral("progress"), s->working ? s->programProgress : -1 },
        { QStringLiteral("sign"), sign(session) }, { QStringLiteral("signLabel"), signLabel(sign(session)) },
        { QStringLiteral("asks"), s->waiting == QStringLiteral("blocked") },
        { QStringLiteral("folderName"), folderName(s->workingDirectory) },
        { QStringLiteral("hostLabel"), local ? tr("This computer") : computerOf(*s) },
        { QStringLiteral("ownerUserId"), s->ownerUserId },
        { QStringLiteral("kind"), s->kind }, { QStringLiteral("workingDirectory"), local ? withSlashes(s->workingDirectory) : QString {} },
        { QStringLiteral("displayDirectory"), s->workingDirectory },
        { QStringLiteral("program"), s->program }, { QStringLiteral("programAccount"), s->programAccount },
        { QStringLiteral("programOutside"), local && s->programOutside },
        { QStringLiteral("programNote"), local && s->face.isEmpty() ? s->programNote : QString {} },
        { QStringLiteral("programSettings"), s->programSettings }, { QStringLiteral("programLive"), s->programLive },
        { QStringLiteral("programPending"), s->programPending },
        { QStringLiteral("connectedUsers"), s->connectedUsers },
        { QStringLiteral("placeKind"), s->placeKind }, { QStringLiteral("placeName"), s->placeName },
        { QStringLiteral("placeLabel"), placeLabel(session) }, { QStringLiteral("root"), s->root },
        { QStringLiteral("ownerName"), s->ownerName }, { QStringLiteral("projectId"), s->projectId },
        { QStringLiteral("projectName"), s->projectName }, { QStringLiteral("status"), s->status }, { QStringLiteral("message"), s->message },
        { QStringLiteral("connectionState"), s->connectionState }, { QStringLiteral("stalled"), !local && s->stalled },
        { QStringLiteral("noAccess"), noAccess }, { QStringLiteral("away"), !local && p.away },
        { QStringLiteral("trouble"), trouble }, { QStringLiteral("troubled"), troubled },
        { QStringLiteral("direct"), !local && s->direct }, { QStringLiteral("look"), s->look },
        { QStringLiteral("face"), s->face }, { QStringLiteral("shownFace"), s->shownFace },
        { QStringLiteral("canSwitchFace"), !s->face.isEmpty() || s->shownFace == QLatin1StringView("chat") },
        { QStringLiteral("startingChat"), s->startingChat }, { QStringLiteral("helpers"), s->helpers },
        { QStringLiteral("stopped"), s->stopped }, { QStringLiteral("offersContinue"), s->stopped && p.canType && !s->working },
        { QStringLiteral("added"), s->added }, { QStringLiteral("removed"), s->removed },
        { QStringLiteral("isOwner"), s->isOwner }, { QStringLiteral("showsScreen"), s->showsScreen },
        { QStringLiteral("hostDeviceId"), local ? QString {} : s->hostDeviceId },
        { QStringLiteral("sharedWith"), s->sharedWith }, { QStringLiteral("canControl"), p.canType },
        { QStringLiteral("canClose"), p.canType || (!local && p.away) }, { QStringLiteral("hidden"), s->hidden },
        { QStringLiteral("dosi"), s->dosi }, { QStringLiteral("computerId"), s->hostDeviceId },
        { QStringLiteral("hasDesktopRun"), desktop },
        { QStringLiteral("canvas"), canvas.isEmpty() ? QVariant {} : QVariant(canvas) } };
}
SessionCatalogModel::Session SessionCatalogModel::decode(const QJsonObject& o)
{
    const auto text = [&](QLatin1StringView key) { return o.value(key).toString(); };
    const auto flag = [&](QLatin1StringView key) { return o.value(key).toBool(); };
    const auto list = [&](QLatin1StringView key) { return o.value(key).toVariant().toStringList(); };
    const auto map = [&](QLatin1StringView key) { return o.value(key).toObject().toVariantMap(); };
    const auto report = o.value("programStatus"_L1).toObject();
    const auto context = o.value("context"_L1).toObject();
    const auto place = context.value("place"_L1).toObject();
    const auto changes = o.value("changes"_L1).toObject();
    const auto lines = [&](QLatin1StringView key) {
        return static_cast<int>(std::min<qint64>(changes.value(key).toInteger(-1), std::numeric_limits<int>::max()));
    };
    return {
        .id = text("id"_L1),
        .incarnationId = text("incarnationId"_L1),
        .name = text("name"_L1),
        .program = text("program"_L1),
        .programAccount = o.value("programAccount"_L1).toInt(-1),
        .programOutside = flag("programOutside"_L1),
        .programNote = text("programNote"_L1),
        .programSettings = map("programSettings"_L1),
        .programLive = map("programLive"_L1),
        .programPending = map("programPending"_L1),
        .working = flag("working"_L1),
        .waiting = text("waiting"_L1),
        .activity = text("activity"_L1),
        .programKind = report.value("kind"_L1).toString(),
        .programTitle = report.value("title"_L1).toString(),
        .programMessage = report.value("message"_L1).toString(),
        .programProgress = report.value("progress"_L1).toInt(-1),
        .placeKind = place.value("kind"_L1).toString(),
        .placeName = place.value("name"_L1).toString(),
        .root = context.value("root"_L1).toBool(),
        .repository = flag("repository"_L1),
        .connectedUsers = list("connectedUsers"_L1),
        .kind = text("kind"_L1),
        .workingDirectory = text("workingDir"_L1),
        .repositoryDirectory = text("repositoryDir"_L1),
        .ownerUserId = text("ownerUserId"_L1),
        .ownerName = text("ownerName"_L1),
        .hostDeviceId = text("hostDeviceId"_L1),
        .hostName = text("hostName"_L1),
        .projectId = text("projectId"_L1),
        .projectName = text("projectName"_L1),
        .status = text("status"_L1),
        .connectionState = text("connectionState"_L1),
        .look = o.value("look"_L1).toString(QStringLiteral("dark")),
        .face = text("face"_L1),
        .shownFace = o.value("shownFace"_L1).toString(QStringLiteral("terminal")),
        .startingChat = flag("startingChat"_L1),
        .helpers = o.value("helpers"_L1).toInt(),
        .stalled = flag("stalled"_L1),
        .direct = flag("direct"_L1),
        .showsScreen = flag("showsScreen"_L1),
        .stopped = flag("stopped"_L1),
        .added = lines("added"_L1),
        .removed = lines("removed"_L1),
        .message = text("message"_L1),
        .sharedWith = list("sharedWith"_L1),
        .restoredFrom = text("restoredFrom"_L1),
        .canvas = map("canvas"_L1),
        .isOwner = flag("isOwner"_L1),
        .attention = flag("attention"_L1),
        .unread = flag("unread"_L1),
        .hidden = flag("hidden"_L1),
        .dosi = flag("dosi"_L1),
    };
}
void SessionCatalogModel::apply(const QJsonObject& event)
{
    QVector<Session> result;
    for (const auto& value : event.value(QStringLiteral("sessions")).toArray())
        result.append(decode(value.toObject()));
    if (!m_arrangement.isEmpty())
        result = arranged(std::move(result), m_arrangement);
    QStringList attention;
    QStringList unseen;
    QStringList hidden;
    for (const auto& next : result) {
        if (next.attention)
            attention.append(next.id);
        if (next.attention || next.unread)
            unseen.append(next.id);
        if (const auto before = session(next.id); next.hidden && before && !before->hidden)
            hidden.append(next.id);
    }
    const bool attentionMoved = attention != m_attention || unseen != m_unseen;
    if (m_state == Loaded && !attentionMoved && samePresentation(m_sessions, result)) {
        m_sessions = std::move(result);
        emit authoritativeSnapshotApplied();
        return;
    }
    const auto counted = m_sessions.size();
    const auto wasState = m_state;
    const auto hadError = !m_error.isEmpty();
    m_sessions = std::move(result);
    m_attention = std::move(attention);
    m_unseen = std::move(unseen);
    m_state = Loaded;
    m_error.clear();
    publish();
    if (attentionMoved)
        emit attentionChanged();
    if (m_sessions.size() != counted)
        emit countChanged();
    if (wasState != Loaded || hadError)
        emit authorityStateChanged();
    emit authoritativeSnapshotApplied();
    if (!hidden.isEmpty())
        emit sessionsHidden(hidden);
}
void SessionCatalogModel::applyDosiCanvases(const QJsonObject& event)
{
    QVector<Session> result;
    for (const auto& value : event.value(QStringLiteral("canvases")).toArray())
        result.append(decode(value.toObject()));
    m_dosiCanvases = std::move(result);
    emit dosiCanvasesChanged();
}
void SessionCatalogModel::arrange(const QStringList& ids, const QString& request)
{
    m_arrangedFrom.clear();
    for (const auto& session : std::as_const(m_sessions)) {
        if (ids.contains(session.id))
            m_arrangedFrom.append(session.id);
    }
    m_arrangement = ids;
    m_arrangementRequest = request;
    reorder(ids);
}
void SessionCatalogModel::answered(const QString& request, bool refused)
{
    if (request.isEmpty() || request != m_arrangementRequest)
        return;
    if (refused)
        reorder(m_arrangedFrom);
    forgetArrangement();
}
void SessionCatalogModel::forgetArrangement()
{
    m_arrangement.clear();
    m_arrangedFrom.clear();
    m_arrangementRequest.clear();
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
    m_sessionsCache.reset();
    m_listedCache.reset();
    m_groupsCache.reset();
    emit changed();
}
bool SessionCatalogModel::samePresentation(const QVector<Session>& before, const QVector<Session>& after) const
{
    return std::ranges::equal(before, after, [this](const Session& left, const Session& right) {
        return left.id == right.id && left.incarnationId == right.incarnationId
            && left.repository == right.repository && left.repositoryDirectory == right.repositoryDirectory
            && fields(left) == fields(right);
    });
}

void SessionCatalogModel::resetRuntimeAuthority()
{
    const bool hadTransfers = !m_sending.isEmpty();
    const bool hadViews = !m_views.isEmpty();
    m_sessions.clear();
    m_dosiCanvases.clear();
    m_sending.clear();
    m_views.clear();
    forgetArrangement();
    m_attention.clear();
    m_unseen.clear();
    m_state = Loading;
    m_error.clear();
    publish();
    if (hadTransfers)
        emit sendingChanged();
    if (hadViews)
        emit visibleChanged();
    emit attentionChanged();
    emit dosiCanvasesChanged();
    emit countChanged();
    emit authorityStateChanged();
}
void SessionCatalogModel::beginRefresh()
{
    m_state = Loading;
    m_error.clear();
    emit authorityStateChanged();
}
void SessionCatalogModel::fail(QString error)
{
    m_state = Failed;
    m_error = std::move(error);
    emit authorityStateChanged();
}
}
