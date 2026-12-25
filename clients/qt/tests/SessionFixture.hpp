#pragma once
#include "presentation/sessions/SessionCatalogModel.hpp"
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

/// A running session that this computer reaches, with what the runtime says a person can do with it.
inline QJsonObject session(int value, bool remote = false, const QJsonObject& more = {})
{
    return with({ { u"id"_s, id(value) }, { u"incarnationId"_s, id(value + 100) }, { u"name"_s, u"Terminal"_s },
                    { u"kind"_s, remote ? u"remote"_s : u"local"_s }, { u"workingDir"_s, u"/repo"_s }, { u"isOwner"_s, true },
                    { u"status"_s, u"running"_s }, { u"connectionState"_s, remote ? u"connected"_s : u"local"_s },
                    { u"sharedWith"_s, QJsonArray {} }, { u"isConnected"_s, true }, { u"canOpen"_s, true },
                    { u"canControl"_s, true }, { u"canClose"_s, true }, { u"canAsk"_s, true } },
        more);
}

/// A runtime that keeps what the app sends. The test says what it answers.
class Commands : public kodosi::CommandSink, public kodosi::VideoWatcher {
public:
    QList<QJsonObject> values;
    /// What the app wrote into pipes.
    QList<std::pair<QString, QByteArray>> frames;
    /// What the runtime says when it gets a command or a frame.
    std::int32_t code = 0;
    QHash<QString, std::shared_ptr<kodosi::VideoSink>> watched;

    void watch(const QString& pipe, std::shared_ptr<kodosi::VideoSink> sink) override { watched.insert(pipe, std::move(sink)); }
    void unwatch(const QString& pipe) override { watched.remove(pipe); }
    Sent sendFrame(const QString& pipe, const QByteArray& frame) override
    {
        frames.append({ pipe, frame });
        return taken(code);
    }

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
        say(u"account.state"_s, { { u"step"_s, userId.isEmpty() ? u"signedOut"_s : u"ready"_s } });
    }
    void list(const QJsonArray& sessions) { say(u"sessions.snapshot"_s, { { u"sessions"_s, sessions } }); }

    void answer(const QJsonObject& command, const QJsonObject& result = {})
    {
        reply(command, result.isEmpty() ? u"command.done"_s : u"command.result"_s, result);
    }
    void refuse(const QJsonObject& command, const QString& message, const QString& cause = {})
    {
        reply(command, u"command.error"_s, { { u"message"_s, message }, { u"cause"_s, cause } });
    }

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
    void reply(const QJsonObject& command, const QString& type, const QJsonObject& event)
    {
        say(type, with(event, { { u"operation"_s, command["type"_L1] }, { u"requestId"_s, command["requestId"_L1] } }));
    }
};
}
