#include "presentation/dosi/DosiWords.hpp"

#include <QHash>
#include <QLocale>

using namespace Qt::StringLiterals;

namespace kodosi {

QString DosiWords::icon(const QString& action)
{
    static const QHash<QString, QString> icons { { u"look"_s, u"eye"_s },
        { u"read"_s, u"doc"_s },
        { u"type"_s, u"keyboard"_s }, { u"press"_s, u"command"_s },
        { u"start"_s, u"play"_s }, { u"interrupt"_s, u"stop.fill"_s },
        { u"close"_s, u"close"_s }, { u"show"_s, u"windows"_s },
        { u"wait"_s, u"clock"_s }, { u"post"_s, u"chats"_s },
        { u"run"_s, u"prompt"_s }, { u"write"_s, u"compose"_s },
        { u"edit"_s, u"edit"_s }, { u"search"_s, u"search"_s },
        { u"fetch"_s, u"web"_s }, { u"plan"_s, u"tasks"_s },
        { u"delegate"_s, u"agents"_s } };
    return icons.value(action, u"tools"_s);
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
    if (name == "listening"_L1)
        return tr("Listening");
    if (name == "thinking"_L1)
        return tr("Thinking");
    if (name == "reading"_L1)
        return tr("Reading");
    if (name == "working"_L1)
        return tr("Working");
    if (name == "talking"_L1)
        return tr("Writing");
    if (name == "asking"_L1)
        return tr("Asking you");
    if (name == "stuck"_L1)
        return tr("Stuck");
    if (name == "stopping"_L1)
        return tr("Stopping");
    if (name == "off"_L1)
        return tr("Off");
    return tr("Ready");
}

}
