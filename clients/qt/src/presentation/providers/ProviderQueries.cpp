#include "presentation/providers/ProviderQueries.hpp"
#include "runtime/CommandSink.hpp"

#include <utility>

using namespace Qt::StringLiterals;

namespace kodosi {
namespace {
bool every(const QString&, const QJsonObject&)
{
    return true;
}
}

ProviderQueries::ProviderQueries(CommandSink& commands, QObject* parent)
    : QObject(parent)
    , m_commands(commands)
{
}

bool ProviderQueries::busy() const
{
    return m_commands.asks(this, every);
}

void ProviderQueries::request(QLatin1StringView type, const QString& provider, const QString& directory, QJsonObject fields,
    std::function<void(const QJsonObject&)> receive)
{
    fields.insert("provider"_L1, provider);
    if (!directory.isEmpty())
        fields.insert("workingDirectory"_L1, directory);
    m_commands.forget(this, type);
    m_error.clear();
    m_commands.ask(type, std::move(fields), this, [this, receive = std::move(receive)](const CommandSink::Answer& answer) {
        if (answer)
            receive(answer->value("result"_L1).toObject());
        else
            m_error = answer.error().message;
        emit statusChanged();
    });
    emit statusChanged();
}

void ProviderQueries::clearQueries()
{
    m_commands.forget(this, every);
    m_error.clear();
}
}
