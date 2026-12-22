#include "app/AppActivation.hpp"

#include <QJsonDocument>
#include <QJsonObject>
#include <QMetaObject>
#include <QUuid>

#include <algorithm>
#include <utility>

using namespace Qt::StringLiterals;

namespace kodosi {
namespace {
const auto linkStart = u"kodosi://notification/"_s;
constexpr auto tokenVariable = "XDG_ACTIVATION_TOKEN";
}

QString notificationLink(const QString& sessionId)
{
    return linkStart + sessionId;
}

std::optional<QString> notifiedSession(const QString& link)
{
    const auto id = link.startsWith(linkStart) ? QUuid::fromString(link.sliced(linkStart.size())) : QUuid {};
    return id.isNull() ? std::nullopt : std::optional(id.toString(QUuid::WithoutBraces));
}

QByteArray AppActivation::toJson() const
{
    return QJsonDocument(QJsonObject { { u"notification"_s, sessionId.isEmpty() ? QString {} : notificationLink(sessionId) },
                             { u"token"_s, token } })
        .toJson(QJsonDocument::Compact);
}

// Any program of the person can start the app with these words.
AppActivation AppActivation::fromJson(const QByteArray& json)
{
    const auto object = QJsonDocument::fromJson(json).object();
    const auto token = object["token"_L1].toString();
    const auto version = object["appVersion"_L1].toString();
    const bool plain = version.size() <= 32 && std::ranges::all_of(version, [](QChar character) {
        return character.isLetterOrNumber() || character == u'.' || character == u'-' || character == u'+';
    });
    return { .sessionId = notifiedSession(object["notification"_L1].toString()).value_or(QString {}),
        .token = isSafeActivationToken(token) ? token : QString {}, .appVersion = plain ? version : QString {} };
}

void AppActivations::receive(const uint8_t* json, uintptr_t length, void* activations)
{
    auto* self = static_cast<AppActivations*>(activations);
    const auto activation
        = AppActivation::fromJson(QByteArray(reinterpret_cast<const char*>(json), static_cast<qsizetype>(length)));
    QMetaObject::invokeMethod(
        self,
        [self, activation] {
            if (self->m_handler)
                self->m_handler(activation);
            else if (self->m_waiting.size() < 16)
                self->m_waiting.append(activation);
        },
        Qt::QueuedConnection);
}

void AppActivations::setHandler(std::function<void(const AppActivation&)> handler)
{
    m_handler = std::move(handler);
    for (const auto& activation : std::exchange(m_waiting, {}))
        m_handler(activation);
}

bool isSafeActivationToken(const QString& token)
{
    return token.toUtf8().size() <= 1024
        && std::ranges::none_of(token, [](QChar character) { return character.category() == QChar::Other_Control; });
}

QString takeActivationToken()
{
    const auto token = qEnvironmentVariable(tokenVariable);
    qunsetenv(tokenVariable);
    return isSafeActivationToken(token) ? token : QString {};
}

void withActivationToken(const QString& token, const std::function<void()>& action)
{
    if (!token.isEmpty())
        qputenv(tokenVariable, token.toUtf8());
    action();
    if (!token.isEmpty())
        qunsetenv(tokenVariable);
}

}
