#include "presentation/dosi/DosiWords.hpp"

#include <QHash>
#include <QLocale>

namespace kodosi {

QString DosiWords::icon(const QString& action)
{
    static const QHash<QString, QString> icons { { QStringLiteral("look"), QStringLiteral("eye") },
        { QStringLiteral("read"), QStringLiteral("doc") },
        { QStringLiteral("type"), QStringLiteral("keyboard") }, { QStringLiteral("press"), QStringLiteral("command") },
        { QStringLiteral("start"), QStringLiteral("play") }, { QStringLiteral("interrupt"), QStringLiteral("stop.fill") },
        { QStringLiteral("close"), QStringLiteral("close") }, { QStringLiteral("show"), QStringLiteral("windows") },
        { QStringLiteral("wait"), QStringLiteral("clock") }, { QStringLiteral("post"), QStringLiteral("chats") },
        { QStringLiteral("run"), QStringLiteral("prompt") }, { QStringLiteral("write"), QStringLiteral("compose") },
        { QStringLiteral("edit"), QStringLiteral("edit") }, { QStringLiteral("search"), QStringLiteral("search") },
        { QStringLiteral("fetch"), QStringLiteral("web") }, { QStringLiteral("plan"), QStringLiteral("tasks") },
        { QStringLiteral("delegate"), QStringLiteral("agents") } };
    return icons.value(action, QStringLiteral("tools"));
}

QString DosiWords::day(const QDateTime& date, const QDateTime& now)
{
    const auto days = date.date().daysTo(now.date());
    if (days == 0) {
        const auto hour = date.time().hour();
        return hour < 12 ? tr("this morning") : hour < 17 ? tr("this afternoon") : tr("this evening");
    }
    if (days == 1)
        return tr("yesterday");
    if (days > 1 && days < 7) {
        const auto weekday = QLocale().dayName(date.date().dayOfWeek());
        return QLocale().language() == QLocale::English ? weekday.toLower() : weekday;
    }
    return QLocale().toString(date.date(), tr("d MMM"));
}

QString DosiWords::mood(const QString& name)
{
    if (name == QStringLiteral("listening"))
        return tr("Listening");
    if (name == QStringLiteral("thinking"))
        return tr("Thinking");
    if (name == QStringLiteral("reading"))
        return tr("Reading");
    if (name == QStringLiteral("working"))
        return tr("Working");
    if (name == QStringLiteral("talking"))
        return tr("Writing");
    if (name == QStringLiteral("asking"))
        return tr("Asking you");
    if (name == QStringLiteral("stuck"))
        return tr("Stuck");
    if (name == QStringLiteral("stopping"))
        return tr("Stopping");
    if (name == QStringLiteral("off"))
        return tr("Off");
    return tr("Ready");
}

}
