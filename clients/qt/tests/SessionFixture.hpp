#pragma once
#include "presentation/SessionCatalogModel.hpp"
#include "runtime/RuntimeBridge.hpp"

#include <QJsonArray>
#include <QJsonDocument>

#include <algorithm>
#include <memory>
#include <utility>

namespace test {
using namespace Qt::StringLiterals;

inline QString id(int value)
{
    return u"0198aaaa-0000-7000-8000-%1"_s.arg(value, 12, 16, u'0');
}

inline QJsonObject with(QJsonObject object, const QJsonObject& more)
{
    for (auto field = more.begin(); field != more.end(); ++field)
        object.insert(field.key(), field.value());
    return object;
}

inline QJsonObject session(int value, bool remote = false, const QJsonObject& more = {})
{
    return with({ { u"id"_s, id(value) }, { u"incarnationId"_s, id(value + 100) }, { u"name"_s, u"Terminal"_s },
                    { u"kind"_s, remote ? u"remote"_s : u"local"_s }, { u"workingDir"_s, u"/repo"_s }, { u"isOwner"_s, true },
                    { u"status"_s, u"running"_s }, { u"connectionState"_s, remote ? u"connected"_s : u"local"_s },
                    { u"sharedWith"_s, QJsonArray {} } },
        more);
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

    /// An event of the account that the app has.
    void say(const QString& type, const QJsonObject& event = {})
    {
        receive(with(event,
            { { u"type"_s, type }, { u"accountUserId"_s, account().userId }, { u"accountEpoch"_s, static_cast<qint64>(account().epoch) } }));
    }
    /// The runtime becomes ready for an account. Each time is a later one.
    void signIn(const QString& userId)
    {
        setAccount({ .userId = userId, .epoch = account().epoch + 1 });
        say(u"system.ready"_s);
        say(userId.isEmpty() ? u"auth.required"_s : u"auth.ready"_s, { { u"userId"_s, userId }, { u"enrolled"_s, true } });
    }
    void list(const QJsonArray& sessions) { say(u"sessions.snapshot"_s, { { u"sessions"_s, sessions } }); }

    void answer(const QJsonObject& command, const QJsonObject& result = {}) { reply(command, u".result"_s, result); }
    void refuse(const QJsonObject& command, const QString& message, const QString& cause = {})
    {
        reply(command, u".error"_s, { { u"message"_s, message }, { u"cause"_s, cause } });
    }
    void lose(const QString& message) { endQuestions({ .message = message, .cause = u"lost"_s }); }

    [[nodiscard]] QList<QJsonObject> of(const QString& type) const
    {
        QList<QJsonObject> found;
        std::ranges::copy_if(values, std::back_inserter(found), [&type](const QJsonObject& value) { return value["type"_L1] == type; });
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
    void reply(const QJsonObject& command, const QString& kind, const QJsonObject& event)
    {
        const auto operation = command["type"_L1].toString();
        say(operation.section(u'.', 0, 0) + kind, with(event, { { u"operation"_s, operation }, { u"requestId"_s, command["requestId"_L1] } }));
    }
};
}
