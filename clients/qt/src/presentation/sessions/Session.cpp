#include "presentation/sessions/Session.hpp"

using namespace Qt::StringLiterals;

namespace kodosi {
namespace {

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
    const auto condition = entry["condition"_L1].toObject();
    const bool local = session.local();
    const bool away = flag("hostOffline"_L1);
    const bool working = flag("working"_L1);
    // The engine says what a person can do with the session and has the words for its state.
    const auto trouble = session.blocked() || away ? text("statusLabel"_L1) : QString {};
    const auto sign = text("sign"_L1);
    const auto face = text("face"_L1);
    const auto shownFace = entry["shownFace"_L1].toString(u"terminal"_s);
    // The app reads the revision of a controlled window itself, and it changes too often for a new list.
    auto canvas = session.canvas.toVariantMap();
    const bool desktop = canvas.remove(u"desktopRevision"_s) > 0;
    return { { u"id"_s, session.id }, { u"incarnationId"_s, session.incarnationId }, { u"name"_s, session.name },
        { u"kind"_s, session.kind }, { u"status"_s, session.status }, { u"message"_s, session.message },
        { u"connectionState"_s, session.connectionState }, { u"isOwner"_s, session.isOwner }, { u"hidden"_s, session.hidden },
        { u"dosi"_s, session.dosi }, { u"direct"_s, !local && flag("direct"_L1) },
        { u"connected"_s, flag("isConnected"_L1) }, { u"waitsForConnection"_s, flag("waitsForConnection"_L1) },
        { u"unreachable"_s, flag("unreachable"_L1) },
        { u"noAccess"_s, session.blocked() }, { u"away"_s, away }, { u"trouble"_s, trouble },
        { u"troubled"_s, flag("isTroubled"_L1) },
        { u"condition"_s, condition["words"_L1].toString() }, { u"wrong"_s, condition["wrong"_L1].toBool() },
        { u"activity"_s, text("activity"_L1) }, { u"summary"_s, text("summary"_L1) },
        { u"working"_s, working }, { u"progress"_s, working ? report["progress"_L1].toInt(-1) : -1 },
        { u"sign"_s, sign }, { u"signLabel"_s, Session::signLabel(sign) }, { u"waiting"_s, session.waiting },
        { u"needsYou"_s, flag("needsYou"_L1) },
        { u"stopped"_s, flag("stopped"_L1) }, { u"offersContinue"_s, flag("offersContinue"_L1) },
        { u"hostLabel"_s, text("hostLabel"_L1) },
        { u"hostDeviceId"_s, local ? QString {} : session.hostDeviceId }, { u"computerId"_s, session.hostDeviceId },
        { u"ownerUserId"_s, session.ownerUserId }, { u"ownerName"_s, session.ownerName },
        { u"projectId"_s, session.projectId }, { u"projectName"_s, text("projectName"_L1) },
        { u"sharedWith"_s, session.sharedWith }, { u"connectedUsers"_s, entry["connectedUsers"_L1].toVariant().toStringList() },
        { u"joined"_s, map("joined"_L1) },
        { u"folderName"_s, text("folderName"_L1) }, { u"displayDirectory"_s, session.workingDirectory },
        { u"workingDirectory"_s, local ? withSlashes(session.workingDirectory) : QString {} },
        { u"placeKind"_s, place["kind"_L1].toString() }, { u"placeName"_s, place["name"_L1].toString() },
        { u"placeLabel"_s, text("placeLabel"_L1) }, { u"root"_s, context["root"_L1].toBool() },
        { u"program"_s, session.program }, { u"programAccount"_s, entry["programAccount"_L1].toInt(-1) },
        { u"programOutside"_s, local && flag("programOutside"_L1) },
        { u"programNote"_s, local && face.isEmpty() ? text("programNote"_L1) : QString {} },
        { u"programSettings"_s, map("programSettings"_L1) }, { u"programLive"_s, map("programLive"_L1) },
        { u"programPending"_s, map("programPending"_L1) }, { u"look"_s, entry["look"_L1].toString(u"dark"_s) },
        { u"face"_s, face }, { u"shownFace"_s, shownFace }, { u"canSwitchFace"_s, flag("canSwitchFace"_L1) },
        { u"showsChat"_s, flag("showsChat"_L1) }, { u"showsChatProgress"_s, flag("showsChatProgress"_L1) },
        { u"startingChat"_s, flag("startingChat"_L1) }, { u"helpers"_s, entry["helpers"_L1].toInt() },
        { u"added"_s, changes["added"_L1].toInteger(-1) }, { u"removed"_s, changes["removed"_L1].toInteger(-1) },
        { u"canControl"_s, session.canControl }, { u"canClose"_s, flag("canClose"_L1) },
        { u"showsScreen"_s, flag("showsScreen"_L1) }, { u"hasDesktopRun"_s, desktop && session.hasPrivateDesktop },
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
        .isOwner = flag("isOwner"_L1),
        .attention = flag("attention"_L1),
        .unread = flag("unread"_L1),
        .hidden = flag("hidden"_L1),
        .dosi = flag("dosi"_L1),
        .canOpen = flag("canOpen"_L1),
        .canControl = flag("canControl"_L1),
        .hasPrivateDesktop = flag("hasPrivateDesktop"_L1),
        .hostLabel = text("hostLabel"_L1),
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
