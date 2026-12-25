#include "presentation/Pipes.hpp"
#include "presentation/sessions/SessionCatalogModel.hpp"

#include <kodosi_runtime.h>

#include <algorithm>
#include <utility>

using namespace Qt::StringLiterals;

namespace kodosi {
namespace {
const auto chatKey = u"chat"_s;
}

Pipes::Pipes(CommandSink& commands, VideoWatcher& videos, SessionCatalogModel& sessions, QObject* parent)
    : QObject(parent)
    , m_commands(commands)
    , m_videos(videos)
    , m_sessions(sessions)
{
    connect(&sessions, &SessionCatalogModel::received, this, &Pipes::observe);
    connect(&sessions, &SessionCatalogModel::dosiCanvasesChanged, this, &Pipes::observe);
    hear("pipe.opened"_L1, [this](const QString& pipe, Pipe& open, const QJsonObject&) {
        open.isOpen = true;
        emit opened(pipe);
    });
    hear("pipe.lost"_L1, [this](const QString& pipe, Pipe& open, const QJsonObject& event) {
        open.isOpen = false;
        emit lost(pipe, event["message"_L1].toString());
    });
    hear("pipe.closed"_L1, [this](const QString& pipe, Pipe&, const QJsonObject&) {
        remove(pipe);
        emit closed(pipe, {});
    });
    connect(&commands, &CommandSink::frameCame, this, [this](const QString& connection, const QByteArray& frame) {
        const auto open = byConnection(connection);
        if (open == m_open.end())
            return;
        const auto pipe = QString(open.key());
        if (open->key == chatKey)
            emit chatReceived(pipe, frame);
        else
            emit received(pipe, QString::fromLatin1(frame.toBase64()));
    });
}

Pipes::~Pipes()
{
    for (auto& open : m_open)
        unwatch(open);
}

void Pipes::hear(
    QLatin1StringView type, std::function<void(const QString& pipe, Pipe& open, const QJsonObject& event)> heard)
{
    m_commands.hear(type, this, [this, heard = std::move(heard)](const QJsonObject& event) {
        if (const auto open = byConnection(event["pipe"_L1].toString()); open != m_open.end())
            heard(QString(open.key()), *open, event);
    });
}

QHash<QString, Pipes::Pipe>::iterator Pipes::byConnection(const QString& connection)
{
    return connection.isEmpty() ? m_open.end() : std::ranges::find(m_open, connection, &Pipe::connection);
}

QString Pipes::open(const QString& sessionId, const QString& key)
{
    return openPipe(sessionId, key, {});
}

QString Pipes::openChat(const QString& sessionId)
{
    return open(sessionId, chatKey);
}

QString Pipes::openVideo(const QString& sessionId, const QString& key, std::shared_ptr<VideoSink> sink)
{
    const auto held = std::ranges::find_if(
        m_open, [&](const Pipe& open) { return open.video && open.sessionId == sessionId && open.key == key; });
    if (held != m_open.end()) {
        const auto taken = held.key();
        close(taken);
        emit closed(taken, {});
    }
    return openPipe(sessionId, key, std::move(sink));
}

QString Pipes::openPipe(const QString& sessionId, const QString& key, std::shared_ptr<VideoSink> video)
{
    const auto pipe = CommandSink::newId();
    m_open.insert(pipe,
        { .sessionId = sessionId, .key = key, .video = std::move(video), .watched = false, .connection = {}, .isOpen = false });
    connectPipe(pipe, pipe);
    if (!connection(pipe).isEmpty())
        return pipe;
    remove(pipe);
    return {};
}

void Pipes::connectPipe(const QString& pipe, const QString& connection)
{
    auto& open = m_open[pipe];
    const QJsonObject fields { { u"sessionId"_s, open.sessionId }, { u"pipe"_s, connection }, { u"key"_s, open.key } };
    const auto request = m_commands.ask("pipe.open"_L1, fields, this, [this, pipe, connection](const CommandSink::Answer& answer) {
        const auto found = m_open.find(pipe);
        if (found == m_open.end() || found->connection != connection)
            return;
        if (!answer) {
            remove(pipe);
            emit closed(pipe, answer.error().message);
        } else if (found->video && !std::exchange(found->watched, true)) {
            m_videos.watch(connection, found->video);
        }
    });
    open.isOpen = false;
    open.connection = request.isEmpty() ? QString {} : connection;
}

QString Pipes::connection(const QString& pipe) const
{
    const auto found = m_open.constFind(pipe);
    return found == m_open.cend() ? QString {} : found->connection;
}

bool Pipes::sendFrame(const QString& pipe, const QByteArray& frame, bool motion)
{
    const auto found = m_open.constFind(pipe);
    if (found == m_open.cend() || !found->isOpen)
        return false;
    const auto sent = m_commands.sendFrame(found->connection, frame);
    // Without this frame the two ends no longer agree.
    if (!sent && (!motion || sent.error().code != KODOSI_FFI_BUSY))
        renew(pipe);
    return sent.has_value();
}

void Pipes::send(const QString& pipe, const QString& frame)
{
    sendFrame(pipe, QByteArray::fromBase64(frame.toLatin1()));
}

void Pipes::disconnectPipe(Pipe& open)
{
    unwatch(open);
    if (!open.connection.isEmpty())
        (void)m_commands.send("pipe.close"_L1, { { u"pipe"_s, open.connection } });
}

void Pipes::close(const QString& pipe)
{
    if (const auto found = m_open.find(pipe); found != m_open.end())
        disconnectPipe(*found);
    remove(pipe);
}

void Pipes::unwatch(Pipe& open)
{
    if (std::exchange(open.watched, false))
        m_videos.unwatch(open.connection);
}

void Pipes::remove(const QString& pipe)
{
    const auto found = m_open.find(pipe);
    if (found == m_open.end())
        return;
    unwatch(*found);
    m_open.erase(found);
}

void Pipes::closeAll()
{
    auto pipes = std::exchange(m_open, {});
    for (auto& open : pipes)
        disconnectPipe(open);
    for (const auto& pipe : pipes.keys())
        emit closed(pipe, {});
    emit resetAll();
}

void Pipes::renewPipes()
{
    for (const auto& pipe : m_open.keys())
        renew(pipe);
}

void Pipes::renew(const QString& pipe)
{
    const auto found = m_open.find(pipe);
    if (found == m_open.end() || found->connection.isEmpty())
        return;
    disconnectPipe(*found);
    connectPipe(pipe, CommandSink::newId());
    emit lost(pipe, {});
}

void Pipes::observe()
{
    for (const auto& [pipe, open] : m_open.asKeyValueRange()) {
        if (open.connection.isEmpty() && m_sessions.session(open.sessionId))
            connectPipe(pipe, CommandSink::newId());
    }
}
}
