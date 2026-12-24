#include "presentation/settings/ScreenSharingModel.hpp"
#include "runtime/CommandSink.hpp"

using namespace Qt::StringLiterals;

namespace kodosi {
ScreenSharingModel::ScreenSharingModel(CommandSink& commands, QObject* parent)
    : QObject(parent)
    , m_commands(commands)
{
}

void ScreenSharingModel::refresh()
{
    ask("screen.status"_L1);
}

void ScreenSharingModel::allow(bool allowed)
{
    m_sharing.insert(u"allowed"_s, allowed);
    emit changed();
    ask("screen.allow"_L1, { { u"allowed"_s, allowed } });
}

void ScreenSharingModel::ask(QLatin1StringView type, QJsonObject fields)
{
    m_commands.ask(type, std::move(fields), this, [this, type](const CommandSink::Answer& answer) {
        if (answer)
            m_sharing = answer->toVariantMap();
        m_problem = answer ? QString {} : answer.error().message;
        emit changed();
        if (!answer && type == "screen.allow"_L1)
            refresh();
    });
}
}
