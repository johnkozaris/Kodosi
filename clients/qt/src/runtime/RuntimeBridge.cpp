#include "runtime/RuntimeBridge.hpp"
#include "runtime/RuntimeCall.hpp"
#include <kodosi_runtime.h>

#include <QDebug>
#include <QJsonParseError>
#include <QJsonValue>
#include <QMetaObject>
#include <QThread>
#include <algorithm>
#include <array>
#include <iterator>
#include <utility>
#include <thread>

using namespace Qt::StringLiterals;

namespace kodosi {
namespace {
    QByteArrayView view(const std::uint8_t* bytes, std::uintptr_t length)
    {
        return { bytes, static_cast<qsizetype>(length) };
    }
    StartFailure startFailure()
    {
        kodosi_start_failure_t raw {};
        if (kodosi_last_start_failure(&raw) != 1)
            return {};
        StartFailure result { .message = QString::fromUtf8(raw.message), .outdatedHost = {} };
        if (raw.code == KODOSI_START_HOST_OUTDATED) {
            result.outdatedHost = OutdatedHost { .foreground = raw.host_kind == KODOSI_HOST_KIND_FOREGROUND,
                .pid = raw.host_pid,
                .terminals = raw.host_terminals };
        }
        return result;
    }
}

std::uint64_t TerminalSink::next()
{
    static std::atomic<std::uint64_t> views { 0 };
    return ++views;
}

RuntimeBridge::RuntimeBridge(QObject* parent)
    : TerminalChannel(parent)
{
    m_callbacks->bridge = this;
}
RuntimeBridge::~RuntimeBridge()
{
    {
        std::lock_guard lock(m_callbacks->mutex);
        m_callbacks->bridge = nullptr;
    }
    stop();
}

void RuntimeBridge::startAsync(std::function<void(Started)> completion)
{
    Q_ASSERT(thread() == QThread::currentThread());
    if (isRunning()) { completion({}); return; }
    if (kodosi_protocol_version() != KODOSI_PROTOCOL_VERSION || kodosi_abi_version() != KODOSI_FFI_ABI_VERSION) {
        completion(std::unexpected(StartFailure { tr("This copy of Kodosi is damaged. Install it again."), {} }));
        return;
    }
    if (m_starting) {
        completion(std::unexpected(StartFailure { tr("Kodosi is still starting."), {} }));
        return;
    }
    m_starting = true;
    std::thread([context = m_callbacks, run = ++m_run, completion = std::move(completion)]() mutable {
        const kodosi_callbacks_t callbacks { &RuntimeBridge::runtimeEvents, &RuntimeBridge::terminalData,
            &RuntimeBridge::terminalControl, &RuntimeBridge::terminalConnectResult, &RuntimeBridge::terminalCheckpoint,
            &RuntimeBridge::videoFrame, &RuntimeBridge::videoMessage, &RuntimeBridge::videoStale,
            &RuntimeBridge::videoSound, &RuntimeBridge::videoDetail };
        auto* handle = kodosi_start(&callbacks, sizeof(callbacks), context.get());
        auto refusal = handle ? StartFailure {} : startFailure();
        auto pending = std::shared_ptr<void*>(new void*(handle), [context](void** value) {
            auto* abandoned = *value;
            delete value;
            if (abandoned) std::thread([context, abandoned] { kodosi_stop(abandoned); }).detach();
        });
        {
            std::lock_guard lock(context->mutex);
            if (auto* bridge = context->bridge) {
                QMetaObject::invokeMethod(bridge, [context, run, pending, refusal = std::move(refusal),
                                                      completion = std::move(completion)]() mutable {
                    auto* current = context->bridge;
                    current->m_starting = false;
                    if (current->m_run != run) return;
                    auto* handle = std::exchange(*pending, nullptr);
                    current->m_handle = handle;
                    if (handle) {
                        emit current->runningChanged(true);
                        completion({});
                        current->readEvents();
                    } else {
                        if (refusal.message.isEmpty())
                            refusal.message = tr("Kodosi could not start.");
                        completion(std::unexpected(std::move(refusal)));
                    }
                }, Qt::QueuedConnection);
                return;
            }
        }
    }).detach();
}

void RuntimeBridge::stop() noexcept
{
    Q_ASSERT(thread() == QThread::currentThread());
    ++m_run;
    auto* handle = std::exchange(m_handle, nullptr);
    if (!handle)
        return;
    kodosi_stop(handle);
    {
        std::lock_guard lock(m_callbacks->mutex);
        m_callbacks->videos.clear();
        m_callbacks->terminals.clear();
    }
    setAccount({});
    emit runningChanged(false);
}

void RuntimeBridge::quit(bool update) noexcept
{
    const bool stopsHost = isRunning() && !m_hostForeground;
    stop();
    if (stopsHost)
        kodosi_host_stop(1, update ? 1 : 0);
}

void RuntimeBridge::stopHostAsync(StopPolicy policy, std::function<void(HostStop)> completion)
{
    Q_ASSERT(thread() == QThread::currentThread());
    std::thread([context = m_callbacks, policy, completion = std::move(completion)]() mutable {
        const auto quiet = policy == StopPolicy::QuietUpdate;
        const auto code = kodosi_host_stop(policy == StopPolicy::Force, quiet);
        const bool stopped = code == KODOSI_HOST_STOP_ACCEPTED || (!quiet && code == KODOSI_HOST_STOP_UNREACHABLE);
        const auto result = stopped ? HostStop::Stopped
            : code == KODOSI_HOST_STOP_REFUSED ? HostStop::Refused : HostStop::Failed;
        std::lock_guard lock(context->mutex);
        if (auto* bridge = context->bridge) {
            QMetaObject::invokeMethod(
                bridge, [result, completion = std::move(completion)] { completion(result); }, Qt::QueuedConnection);
        }
    }).detach();
}

std::int32_t RuntimeBridge::post(const QByteArray& command)
{
    if (!isRunning())
        return KODOSI_FFI_RUNTIME_STOPPED;
    return kodosi_send_command(m_handle, runtimeBytes(command), runtimeSize(command));
}

CommandSink::Sent RuntimeBridge::sendFrame(const QString& pipe, const QByteArray& frame)
{
    if (!isRunning())
        return taken(KODOSI_FFI_RUNTIME_STOPPED);
    return taken(kodosi_pipe_send(m_handle, pipe.toLatin1().constData(), runtimeBytes(frame), runtimeSize(frame)));
}

void RuntimeBridge::watch(const QString& pipe, std::shared_ptr<VideoSink> sink)
{
    const auto id = pipe.toUtf8();
    if (!isRunning() || !sink)
        return;
    {
        std::lock_guard lock(m_callbacks->mutex);
        m_callbacks->videos.insert(id, std::move(sink));
    }
    if (const auto result = kodosi_video_watch(m_handle, id.constData()); result != KODOSI_FFI_OK) {
        qWarning().noquote() << "the app could not watch a video:" << result;
        std::lock_guard lock(m_callbacks->mutex);
        m_callbacks->videos.remove(id);
    }
}

void RuntimeBridge::unwatch(const QString& pipe)
{
    const auto id = pipe.toUtf8();
    std::shared_ptr<VideoSink> watched;
    {
        std::lock_guard lock(m_callbacks->mutex);
        watched = m_callbacks->videos.take(id);
    }
    if (watched && isRunning())
        kodosi_video_unwatch(m_handle, id.constData());
}

CommandSink::Sent RuntimeBridge::connectTerminal(const QString& sessionId, std::shared_ptr<TerminalSink> sink)
{
    if (!isRunning())
        return taken(KODOSI_FFI_RUNTIME_STOPPED);
    const auto view = sink->view;
    {
        std::lock_guard lock(m_callbacks->mutex);
        m_callbacks->terminals.insert(view, std::move(sink));
    }
    const auto result = kodosi_terminal_connect(m_handle, sessionId.toUtf8().constData(), view);
    if (result != KODOSI_FFI_OK) {
        std::lock_guard lock(m_callbacks->mutex);
        m_callbacks->terminals.remove(view);
    }
    return taken(result);
}

void RuntimeBridge::disconnectTerminal(std::uint64_t view)
{
    {
        std::lock_guard lock(m_callbacks->mutex);
        m_callbacks->terminals.remove(view);
    }
    if (isRunning())
        kodosi_terminal_disconnect(m_handle, view);
}

CommandSink::Sent RuntimeBridge::sendTerminalInput(std::uint64_t view, QByteArrayView bytes)
{
    if (!isRunning())
        return taken(KODOSI_FFI_RUNTIME_STOPPED);
    return taken(kodosi_terminal_input(m_handle, view, reinterpret_cast<const std::uint8_t*>(bytes.data()),
        static_cast<std::uintptr_t>(bytes.size())));
}

/// Takes what waits, up to so much, so that the views draw once for all of it, and the window goes on while many come.
void RuntimeBridge::readEvents()
{
    for (int taken = 0; taken < 64; ++taken) {
        std::array<char, KODOSI_PIPE_NAME_BYTES> pipe {};
        const auto next = runtimeAnswer([&](std::uint8_t* out, std::uintptr_t capacity) {
            return kodosi_next_event(m_handle, pipe.data(), out, capacity);
        });
        if (!next || next->isEmpty())
            return;
        if (const auto from = QString::fromLatin1(pipe.data()); from.isEmpty())
            deliverEvent(*next);
        else
            emit frameCame(from, *next);
    }
    QMetaObject::invokeMethod(this, &RuntimeBridge::readEvents, Qt::QueuedConnection);
}
void RuntimeBridge::deliverEvent(const QByteArray& payload)
{
    QJsonParseError error;
    const auto event = QJsonValue::fromJson(payload, &error).toObject();
    if (error.error != QJsonParseError::NoError) {
        unreadable({}, u"%1 at byte %2"_s.arg(error.errorString()).arg(error.offset));
        return;
    }
    if (event.isEmpty()) {
        unreadable({}, u"expected a nonempty JSON object"_s);
        return;
    }
    if (event["type"_L1] == "system.ready"_L1) {
        const bool foreground = event["host"_L1] == "foreground"_L1;
        if (std::exchange(m_hostForeground, foreground) != foreground)
            emit hostForegroundChanged();
    }
    receive(event);
}
void RuntimeBridge::runtimeEvents(void* userdata) noexcept
{
    auto& callbacks = *static_cast<CallbackContext*>(userdata);
    std::lock_guard lock(callbacks.mutex);
    if (callbacks.bridge)
        QMetaObject::invokeMethod(callbacks.bridge, &RuntimeBridge::readEvents, Qt::QueuedConnection);
}
std::shared_ptr<TerminalSink> RuntimeBridge::terminalSink(std::uint64_t view, void* userdata) noexcept
{
    auto& callbacks = *static_cast<CallbackContext*>(userdata);
    std::lock_guard lock(callbacks.mutex);
    return callbacks.terminals.value(view);
}
void RuntimeBridge::terminalData(
    std::uint64_t number, const std::uint8_t* bytes, std::uintptr_t length, void* userdata) noexcept
{
    if (const auto sink = terminalSink(number, userdata))
        sink->data(view(bytes, length));
}
void RuntimeBridge::terminalControl(
    std::uint64_t number, const std::uint8_t* json, std::uintptr_t length, void* userdata) noexcept
{
    if (const auto sink = terminalSink(number, userdata))
        sink->control(view(json, length));
}
void RuntimeBridge::terminalConnectResult(std::uint64_t number, std::int32_t result, void* userdata) noexcept
{
    if (const auto sink = terminalSink(number, userdata))
        sink->connected(result);
}
std::int32_t RuntimeBridge::terminalCheckpoint(std::uint64_t number, std::uint16_t rows, std::uint16_t columns, bool console,
    const std::uint8_t* snapshot, std::uintptr_t length, void* userdata) noexcept
{
    const auto sink = terminalSink(number, userdata);
    const TerminalSink::Checkpoint checkpoint { .rows = rows, .columns = columns, .console = console, .snapshot = view(snapshot, length) };
    return sink && sink->restore(checkpoint) ? KODOSI_FFI_OK : KODOSI_FFI_TERMINAL_CHECKPOINT_REJECTED;
}
std::shared_ptr<VideoSink> RuntimeBridge::videoSink(const char* pipe, void* userdata) noexcept
{
    auto& callbacks = *static_cast<CallbackContext*>(userdata);
    std::lock_guard lock(callbacks.mutex);
    return callbacks.videos.value(QByteArray::fromRawData(pipe, static_cast<qsizetype>(qstrlen(pipe))));
}
std::int32_t RuntimeBridge::videoFrame(const char* pipe, const kodosi_video_frame_t* frame, void* userdata) noexcept
{
    const auto sink = videoSink(pipe, userdata);
    if (!sink || !frame || !frame->data)
        return KODOSI_VIDEO_TAKEN;
    std::optional<QRectF> region;
    if (const auto* part = frame->region)
        region = QRectF(part->x, part->y, part->width, part->height);
    const VideoSink::Frame given { .codec = frame->codec,
        .key = frame->kind == KODOSI_VIDEO_KEY,
        .region = region,
        .data = QByteArrayView(frame->data, static_cast<qsizetype>(frame->length)) };
    return sink->take(given) ? KODOSI_VIDEO_TAKEN : KODOSI_VIDEO_FAILED;
}
void RuntimeBridge::videoMessage(const char* pipe, const std::uint8_t* json, std::uintptr_t length, void* userdata) noexcept
{
    if (const auto sink = videoSink(pipe, userdata); sink && json)
        sink->hand(QByteArrayView(json, static_cast<qsizetype>(length)));
}
void RuntimeBridge::videoDetail(const char* pipe, const kodosi_video_detail_t* detail, void* userdata) noexcept
{
    const auto sink = videoSink(pipe, userdata);
    if (!sink || !detail)
        return;
    using Patch = VideoSink::Patch;
    static_assert(std::to_underlying(Patch::Kind::Exact) == KODOSI_DETAIL_EXACT
        && std::to_underlying(Patch::Kind::Clear) == KODOSI_DETAIL_CLEAR && std::to_underlying(Patch::Kind::Reset) == KODOSI_DETAIL_RESET);
    const auto rect = [](const kodosi_video_place_t& place) { return QRect(place.x, place.y, place.width, place.height); };
    Patch patch { .kind = static_cast<Patch::Kind>(detail->kind),
        .size = QSize(detail->width, detail->height),
        .area = rect(detail->area),
        .places = {},
        .png = QByteArrayView(detail->png, static_cast<qsizetype>(detail->length)) };
    patch.places.reserve(static_cast<qsizetype>(detail->place_count));
    std::ranges::transform(std::span(detail->places, detail->place_count), std::back_inserter(patch.places), rect);
    sink->detail(patch);
}
void RuntimeBridge::videoStale(const char* pipe, bool stale, void* userdata) noexcept
{
    if (const auto sink = videoSink(pipe, userdata))
        sink->stale(stale);
}
void RuntimeBridge::videoSound(const char* pipe, std::uint32_t stream, const std::int16_t* samples, std::uintptr_t count,
    void* userdata) noexcept
{
    if (const auto sink = videoSink(pipe, userdata); sink && samples && count)
        sink->sound(stream, { samples, count });
}

}
