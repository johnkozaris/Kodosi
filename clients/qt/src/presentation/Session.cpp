#include "presentation/Session.hpp"
#include "presentation/Agents.hpp"

using namespace Qt::StringLiterals;

namespace kodosi {
namespace {

QString placeLabel(const QJsonObject& place)
{
    const auto kind = place["kind"_L1].toString();
    const auto name = place["name"_L1].toString();
    if (kind == "container"_L1)
        return Session::tr("In the container %1").arg(name);
    if (kind == "vm"_L1)
        return Session::tr("In the virtual machine %1").arg(name);
    return kind.isEmpty() ? QString {} : Session::tr("On %1").arg(name);
}

QVariantMap shownFields(const Session& session)
{
    const auto& entry = session.entry;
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
    const auto trouble = session.blocked() ? Session::tr("No access") : away ? Session::tr("%1 is offline").arg(session.computer()) : QString {};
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
        { u"sign"_s, sign }, { u"signLabel"_s, Session::signLabel(sign) }, { u"waiting"_s, session.waiting },
        { u"needsYou"_s, flag("needsYou"_L1) },
        { u"stopped"_s, stopped }, { u"offersContinue"_s, stopped && session.canType() && !working },
        { u"hostLabel"_s, local ? Session::tr("This computer") : session.computer() },
        { u"hostDeviceId"_s, local ? QString {} : session.hostDeviceId }, { u"computerId"_s, session.hostDeviceId },
        { u"ownerUserId"_s, session.ownerUserId }, { u"ownerName"_s, session.ownerName },
        { u"projectId"_s, session.projectId }, { u"projectName"_s, text("projectName"_L1) },
        { u"sharedWith"_s, session.sharedWith }, { u"connectedUsers"_s, entry["connectedUsers"_L1].toVariant().toStringList() },
        { u"joined"_s, map("joined"_L1) },
        { u"folderName"_s, Session::folderName(session.workingDirectory) }, { u"displayDirectory"_s, session.workingDirectory },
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

}

QString withSlashes(QString path)
{
    const bool drive = path.size() > 2 && path.at(0).unicode() < 0x80 && path.at(0).isLetter()
        && path.at(1) == u':' && (path.at(2) == u'\\' || path.at(2) == u'/');
    if (drive || path.startsWith("\\\\"_L1))
        path.replace(u'\\', u'/');
    return path;
}

Session Session::read(const QJsonObject& entry)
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
    session.fields = shownFields(session);
    return session;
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
    return !ownerName.isEmpty() ? ownerName : tr("Remote computer");
}

QString Session::signLabel(const QString& form)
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

QString Session::folderName(const QString& path)
{
    const auto parts = withSlashes(path).split(u'/', Qt::SkipEmptyParts);
    return parts.isEmpty() ? path : parts.last();
}

}
