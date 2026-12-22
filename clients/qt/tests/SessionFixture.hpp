#pragma once
#include "presentation/SessionCatalogModel.hpp"
#include "runtime/RuntimeBridge.hpp"
#include <QJsonArray>
#include <QJsonDocument>
#include <algorithm>

namespace test {
inline QString id(int value)
{
    return QStringLiteral("0198aaaa-0000-7000-8000-%1").arg(value, 12, 16, QChar(u'0'));
}
inline QJsonObject session(int value, bool remote = false, bool owner = true)
{
    return { { QStringLiteral("id"), id(value) }, { QStringLiteral("incarnationId"), id(value + 100) },
        { QStringLiteral("name"), QStringLiteral("Terminal") },
        { QStringLiteral("kind"), remote ? QStringLiteral("remote") : QStringLiteral("local") },
        { QStringLiteral("workingDir"), QStringLiteral("/repo") }, { QStringLiteral("isOwner"), owner },
        { QStringLiteral("status"), QStringLiteral("running") },
        { QStringLiteral("connectionState"), remote ? QStringLiteral("connected") : QStringLiteral("local") },
        { QStringLiteral("sharedWith"), QJsonArray {} } };
}
inline QJsonObject snapshot(QJsonArray entries)
{
    return { { QStringLiteral("type"), QStringLiteral("sessions.snapshot") },
        { QStringLiteral("sessions"), entries } };
}

/// A runtime that keeps what the app sends. The test says what it answers.
class Commands : public kodosi::CommandSink, public kodosi::VideoWatcher {
public:
    QList<QJsonObject> values;
    /// What the runtime says when it gets a command.
    std::int32_t code = 0;
    QHash<QString, std::shared_ptr<kodosi::VideoSink>> watched;

    void watch(const QString& pipe, std::shared_ptr<kodosi::VideoSink> sink) override { watched.insert(pipe, std::move(sink)); }
    void unwatch(const QString& pipe) override { watched.remove(pipe); }

    /// An event of the account that the app has, unless the event brings another.
    void say(QJsonObject event)
    {
        const auto fill = [&event](const QString& field, const QJsonValue& value) {
            if (!event.contains(field))
                event.insert(field, value);
        };
        fill(QStringLiteral("accountEpoch"), static_cast<qint64>(account().epoch));
        fill(QStringLiteral("accountUserId"), account().userId);
        receive(event);
    }
    void answer(const QJsonObject& command, QJsonObject result = {}) { reply(command, QStringLiteral(".result"), std::move(result)); }
    void refuse(const QJsonObject& command, const QString& message, const QString& cause = {})
    {
        reply(command, QStringLiteral(".error"), { { QStringLiteral("message"), message }, { QStringLiteral("cause"), cause } });
    }
    void lose(const QString& message)
    {
        endQuestions({ .message = message, .cause = QStringLiteral("lost") });
        emit fellBehind(message);
    }

    [[nodiscard]] QList<QJsonObject> of(const QString& type) const
    {
        QList<QJsonObject> found;
        std::ranges::copy_if(values, std::back_inserter(found),
            [&type](const QJsonObject& value) { return value.value(QStringLiteral("type")).toString() == type; });
        return found;
    }
    [[nodiscard]] QJsonObject last(const QString& type) const { return of(type).value(of(type).size() - 1); }
    [[nodiscard]] qsizetype count(const QString& type) const { return of(type).size(); }

protected:
    std::int32_t post(const QByteArray& command) override
    {
        values.append(QJsonDocument::fromJson(command).object());
        return code;
    }

private:
    void reply(const QJsonObject& command, const QString& kind, QJsonObject event)
    {
        const auto operation = command.value(QStringLiteral("type")).toString();
        event.insert(QStringLiteral("type"), operation.section(QLatin1Char('.'), 0, 0) + kind);
        event.insert(QStringLiteral("operation"), operation);
        event.insert(QStringLiteral("requestId"), command.value(QStringLiteral("requestId")));
        say(event);
    }
};
}
