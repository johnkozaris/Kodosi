#include "presentation/CanvasDocuments.hpp"
#include "presentation/SessionCatalogModel.hpp"

#include <kodosi_runtime.h>

#include <QSet>

#include <algorithm>
#include <utility>

using namespace Qt::StringLiterals;

namespace kodosi {
namespace {
constexpr qsizetype partLetters = 256 * 1024 / 3 * 4;
constexpr qsizetype mostFrameBytes = 64 * 1024 * 1024; // canvas::MOST_PIPE_FRAME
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
    if (!data || (*data).size() > mostFrameBytes - m_filling.size() || part["sequence"_L1].toInteger(-1) != m_next) {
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

CanvasDocuments::CanvasDocuments(CommandSink& commands, VideoWatcher& videos, SessionCatalogModel& sessions, QObject* parent)
    : QObject(parent)
    , m_commands(commands)
    , m_videos(videos)
    , m_sessions(sessions)
{
    connect(&sessions, &SessionCatalogModel::authoritativeSnapshotApplied, this, &CanvasDocuments::observe);
    connect(&sessions, &SessionCatalogModel::dosiCanvasesChanged, this, &CanvasDocuments::observe);
    hear("document.opened"_L1, [this](const QString& pipe, Pipe& open, const QJsonObject&) {
        open.parts.open();
        emit opened(pipe);
    });
    hear("document.lost"_L1, [this](const QString& pipe, Pipe& open, const QJsonObject& event) {
        open.parts.close();
        emit lost(pipe, event["message"_L1].toString());
    });
    hear("document.closed"_L1, [this](const QString& pipe, Pipe&, const QJsonObject&) {
        remove(pipe);
        emit closed(pipe, {});
    });
    hear("document.frame"_L1, [this](const QString& pipe, Pipe& open, const QJsonObject& event) {
        const auto taken = open.parts.take(event);
        if (taken.broken)
            renew(pipe);
        else if (taken.frame && open.key == chatKey)
            emit chatReceived(pipe, *taken.frame);
        else if (taken.frame)
            emit received(pipe, QString::fromLatin1(taken.frame->toBase64()));
    });
}

CanvasDocuments::~CanvasDocuments()
{
    for (auto& open : m_pipes)
        unwatch(open);
}

void CanvasDocuments::hear(
    QLatin1StringView type, std::function<void(const QString& pipe, Pipe& open, const QJsonObject& event)> heard)
{
    m_commands.hear(type, this, [this, heard = std::move(heard)](const QJsonObject& event) {
        const auto connection = event["pipe"_L1].toString();
        const auto open = std::ranges::find(m_pipes, connection, &Pipe::connection);
        if (!connection.isEmpty() && open != m_pipes.end())
            heard(QString(open.key()), *open, event);
    });
}

QString CanvasDocuments::open(const QString& sessionId, const QString& key)
{
    return openPipe(sessionId, key, {});
}

QString CanvasDocuments::openChat(const QString& sessionId)
{
    return open(sessionId, chatKey);
}

QString CanvasDocuments::openVideo(const QString& sessionId, const QString& key, std::shared_ptr<VideoSink> sink)
{
    const auto held = std::ranges::find_if(
        m_pipes, [&](const Pipe& open) { return open.video && open.sessionId == sessionId && open.key == key; });
    if (held != m_pipes.end()) {
        const auto taken = held.key();
        close(taken);
        emit closed(taken, {});
    }
    return openPipe(sessionId, key, std::move(sink));
}

QString CanvasDocuments::openPipe(const QString& sessionId, const QString& key, std::shared_ptr<VideoSink> video)
{
    const auto pipe = CommandSink::newId();
    m_pipes.insert(pipe,
        { .sessionId = sessionId, .key = key, .parts = {}, .video = std::move(video), .watched = false, .connection = {} });
    connectPipe(pipe, pipe);
    if (!connection(pipe).isEmpty())
        return pipe;
    remove(pipe);
    return {};
}

void CanvasDocuments::connectPipe(const QString& pipe, const QString& connection)
{
    auto& open = m_pipes[pipe];
    const QJsonObject fields { { u"sessionId"_s, open.sessionId }, { u"pipe"_s, connection }, { u"key"_s, open.key } };
    const auto request = m_commands.ask("document.open"_L1, fields, this, [this, pipe, connection](const CommandSink::Answer& answer) {
        const auto found = m_pipes.find(pipe);
        // Every pipe opens again when the host is ready, so a lost answer closes nothing.
        if (found == m_pipes.end() || found->connection != connection || (!answer && answer.error().cause == "lost"_L1))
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

QString CanvasDocuments::connection(const QString& pipe) const
{
    const auto found = m_pipes.constFind(pipe);
    return found == m_pipes.cend() ? QString {} : found->connection;
}

bool CanvasDocuments::transmit(const QString& pipe, const QString& frame, bool motion)
{
    const auto id = connection(pipe);
    if (id.isEmpty())
        return false;
    for (qsizetype at = 0; at < frame.size(); at += partLetters) {
        const auto sent = m_commands.send("document.send"_L1, { { u"pipe"_s, id },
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

bool CanvasDocuments::send(const QString& pipe, const QString& frame)
{
    return transmit(pipe, frame, false);
}

void CanvasDocuments::sendVideo(const QString& pipe, const QByteArray& bytes, bool motion)
{
    transmit(pipe, QString::fromLatin1(bytes.toBase64()), motion);
}

void CanvasDocuments::disconnectPipe(Pipe& open)
{
    unwatch(open);
    if (!open.connection.isEmpty())
        (void)m_commands.send("document.close"_L1, { { u"pipe"_s, open.connection } });
}

void CanvasDocuments::close(const QString& pipe)
{
    if (const auto found = m_pipes.find(pipe); found != m_pipes.end())
        disconnectPipe(*found);
    remove(pipe);
}

void CanvasDocuments::unwatch(Pipe& open)
{
    if (std::exchange(open.watched, false))
        m_videos.unwatch(open.connection);
}

void CanvasDocuments::remove(const QString& pipe)
{
    const auto found = m_pipes.find(pipe);
    if (found == m_pipes.end())
        return;
    unwatch(*found);
    m_pipes.erase(found);
}

void CanvasDocuments::closeAll()
{
    auto pipes = std::exchange(m_pipes, {});
    for (auto& open : pipes)
        disconnectPipe(open);
    for (const auto& pipe : pipes.keys())
        emit closed(pipe, {});
    emit resetAll();
}

void CanvasDocuments::renewPipes()
{
    for (const auto& pipe : m_pipes.keys())
        renew(pipe);
}

void CanvasDocuments::renew(const QString& pipe)
{
    const auto found = m_pipes.find(pipe);
    if (found == m_pipes.end() || found->connection.isEmpty())
        return;
    disconnectPipe(*found);
    connectPipe(pipe, CommandSink::newId());
    emit lost(pipe, {});
}

void CanvasDocuments::observe()
{
    for (const auto& [pipe, open] : m_pipes.asKeyValueRange()) {
        if (open.connection.isEmpty() && m_sessions.session(open.sessionId))
            connectPipe(pipe, CommandSink::newId());
    }
}
}
