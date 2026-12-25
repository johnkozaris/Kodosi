#include "presentation/Pipes.hpp"
#include "presentation/sessions/SessionCatalogModel.hpp"

#include <kodosi_runtime.h>

#include <QSet>

#include <algorithm>
#include <utility>

using namespace Qt::StringLiterals;

namespace kodosi {
namespace {
constexpr qsizetype partLetters = KODOSI_PIPE_PART_BYTES / 3 * 4;
const auto chatKey = u"chat"_s;
}

void PipeParts::open()
{
    m_filling.clear();
    m_next = 0;
}

void PipeParts::close()
{
    m_filling.clear();
    m_next = -1;
}

PipeParts::Taken PipeParts::take(const QJsonObject& part)
{
    if (m_next < 0)
        return {};
    const auto data = QByteArray::fromBase64Encoding(part["data"_L1].toString().toLatin1(), QByteArray::AbortOnBase64DecodingErrors);
    if (!data || part["sequence"_L1].toInteger(-1) != m_next) {
        close();
        return { .broken = true, .frame = std::nullopt };
    }
    ++m_next;
    const bool more = part["more"_L1].toBool();
    if (m_filling.isEmpty() && !more)
        return { .broken = false, .frame = *data };
    m_filling += *data;
    if (more)
        return {};
    return { .broken = false, .frame = std::exchange(m_filling, {}) };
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
        open.parts.open();
        emit opened(pipe);
    });
    hear("pipe.lost"_L1, [this](const QString& pipe, Pipe& open, const QJsonObject& event) {
        open.parts.close();
        emit lost(pipe, event["message"_L1].toString());
    });
    hear("pipe.closed"_L1, [this](const QString& pipe, Pipe&, const QJsonObject&) {
        remove(pipe);
        emit closed(pipe, {});
    });
    hear("pipe.frame"_L1, [this](const QString& pipe, Pipe& open, const QJsonObject& event) {
        const auto taken = open.parts.take(event);
        if (taken.broken)
            renew(pipe);
        else if (taken.frame && open.key == chatKey)
            emit chatReceived(pipe, *taken.frame);
        else if (taken.frame)
            emit received(pipe, QString::fromLatin1(taken.frame->toBase64()));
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
        const auto connection = event["pipe"_L1].toString();
        const auto open = std::ranges::find(m_open, connection, &Pipe::connection);
        if (!connection.isEmpty() && open != m_open.end())
            heard(QString(open.key()), *open, event);
    });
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
        { .sessionId = sessionId, .key = key, .parts = {}, .video = std::move(video), .watched = false, .connection = {} });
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
        // Every pipe opens again when the host is ready, so a lost answer closes nothing.
        if (found == m_open.end() || found->connection != connection || (!answer && answer.error().cause == "lost"_L1))
            return;
        if (!answer) {
            remove(pipe);
            emit closed(pipe, answer.error().message);
        } else if (found->video && !std::exchange(found->watched, true)) {
            m_videos.watch(connection, found->video);
        }
    });
    open.parts.close();
    open.connection = request.isEmpty() ? QString {} : connection;
}

QString Pipes::connection(const QString& pipe) const
{
    const auto found = m_open.constFind(pipe);
    return found == m_open.cend() ? QString {} : found->connection;
}

bool Pipes::transmit(const QString& pipe, const QString& frame, bool motion)
{
    const auto id = connection(pipe);
    if (id.isEmpty())
        return false;
    for (qsizetype at = 0; at < frame.size(); at += partLetters) {
        const auto sent = m_commands.send("pipe.send"_L1, { { u"pipe"_s, id },
            { u"more"_s, at + partLetters < frame.size() }, { u"data"_s, frame.mid(at, partLetters) } });
        if (!sent) {
            // The next motion says more than this one.
            if (!motion || frame.size() > partLetters || sent.error().code != KODOSI_FFI_BUSY)
                renew(pipe);
            return false;
        }
    }
    return true;
}

bool Pipes::send(const QString& pipe, const QString& frame)
{
    return transmit(pipe, frame, false);
}

void Pipes::sendVideo(const QString& pipe, const QByteArray& bytes, bool motion)
{
    transmit(pipe, QString::fromLatin1(bytes.toBase64()), motion);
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
