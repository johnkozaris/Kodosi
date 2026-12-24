#pragma once

#include "runtime/CommandSink.hpp"

#include <QByteArray>
#include <QByteArrayView>
#include <QHash>
#include <QList>
#include <QRect>
#include <QRectF>
#include <QSize>
#include <QString>

#include <atomic>
#include <cstdint>
#include <expected>
#include <functional>
#include <memory>
#include <mutex>
#include <optional>
#include <span>

struct kodosi_video_frame_t;
struct kodosi_video_detail_t;

namespace kodosi {

struct OutdatedHost {
    bool foreground = false;
    std::uint32_t pid = 0;
    std::uint32_t terminals = 0;
};

enum class StopPolicy { IfEmpty, Force, QuietUpdate };
enum class HostStop { Stopped, Refused, Failed };

struct StartFailure {
    QString message;
    std::optional<OutdatedHost> outdatedHost;
};

class VideoSink {
public:
    struct Frame {
        std::uint8_t codec = 0;
        bool key = false;
        std::optional<QRectF> region;
        QByteArrayView data;
    };
    /// What changes in the exact pixels that lie over the video.
    struct Patch {
        enum class Kind : std::uint8_t { Exact, Clear, Reset };

        Kind kind = Kind::Reset;
        /// The size of the picture that it belongs to.
        QSize size;
        /// Where the exact pixels go.
        QRect area;
        /// The parts of the area that get them, all of it if there are none. To clear, the places that show the video again.
        QList<QRect> places;
        QByteArrayView png;
    };
    virtual ~VideoSink() = default;
    [[nodiscard]] virtual bool take(const Frame& frame) noexcept = 0;
    virtual void detail(const Patch& patch) noexcept = 0;
    virtual void hand(QByteArrayView message) noexcept = 0;
    virtual void stale(bool stale) noexcept = 0;
    virtual void sound(std::uint32_t stream, std::span<const std::int16_t> samples) noexcept = 0;
};

class VideoWatcher {
public:
    virtual ~VideoWatcher() = default;
    virtual void watch(const QString& pipe, std::shared_ptr<VideoSink> sink) = 0;
    virtual void unwatch(const QString& pipe) = 0;
};

struct TerminalSubscription {
    QString sessionId;
    QString subscriptionId;
    std::uint64_t generation;

    bool operator==(const TerminalSubscription&) const = default;
};
struct TerminalData {
    TerminalSubscription subscription;
    std::uint64_t sequence;
    QByteArray bytes;
};
struct TerminalControl {
    TerminalSubscription subscription;
    QByteArray json;
};
struct TerminalConnectResult {
    TerminalSubscription subscription;
    std::int32_t result;
};
struct TerminalCheckpoint {
    TerminalSubscription subscription;
    std::uint64_t nextSequence;
    std::uint16_t rows;
    std::uint16_t columns;
    QByteArray snapshot;
    bool console = false;
};

/// What a terminal view asks of the runtime.
class TerminalChannel : public CommandSink {
public:
    using CommandSink::CommandSink;

    [[nodiscard]] virtual bool isRunning() const noexcept = 0;
    [[nodiscard]] virtual Sent connectTerminal(const TerminalSubscription& subscription) = 0;
    [[nodiscard]] virtual Sent refreshTerminal(const TerminalSubscription& subscription) = 0;
    [[nodiscard]] virtual Sent disconnectTerminal(const TerminalSubscription& subscription) = 0;
    [[nodiscard]] virtual Sent sendTerminalInput(const TerminalSubscription& subscription,
        const QString& expectedRuntimeIncarnationId, QByteArrayView bytes)
        = 0;
};

class TerminalEventSink {
public:
    virtual ~TerminalEventSink() = default;
    virtual void receiveData(TerminalData data) noexcept = 0;
    virtual void receiveControl(TerminalControl control) noexcept = 0;
    virtual void receiveConnectResult(TerminalConnectResult result) noexcept = 0;

    [[nodiscard]] virtual bool installCheckpoint(TerminalCheckpoint checkpoint) noexcept = 0;
};

class RuntimeBridge : public TerminalChannel, public VideoWatcher {
    Q_OBJECT
public:
    using Started = std::expected<void, StartFailure>;
    static constexpr std::uint32_t protocolVersion = 172;

    explicit RuntimeBridge(QObject* parent = nullptr);
    RuntimeBridge(TerminalEventSink& terminalSink, QObject* parent = nullptr);
    ~RuntimeBridge() override;
    RuntimeBridge(const RuntimeBridge&) = delete;
    RuntimeBridge& operator=(const RuntimeBridge&) = delete;

    [[nodiscard]] bool isRunning() const noexcept override;
    [[nodiscard]] bool hostForeground() const noexcept { return m_hostForeground; }
    virtual void startAsync(std::function<void(Started)> completion);
    virtual void stop() noexcept;
    virtual void quit(bool update) noexcept;
    virtual void stopHostAsync(StopPolicy policy, std::function<void(HostStop)> completion);
    void watch(const QString& pipe, std::shared_ptr<VideoSink> sink) override;
    void unwatch(const QString& pipe) override;
    [[nodiscard]] Sent connectTerminal(const TerminalSubscription& subscription) override;
    [[nodiscard]] Sent refreshTerminal(const TerminalSubscription& subscription) override;
    [[nodiscard]] Sent disconnectTerminal(const TerminalSubscription& subscription) override;
    [[nodiscard]] Sent sendTerminalInput(const TerminalSubscription& subscription,
        const QString& expectedRuntimeIncarnationId, QByteArrayView bytes) override;

signals:
    void runningChanged(bool running);
    void hostForegroundChanged();

protected:
    // Callbacks can run synchronously under the runtime's lock, so holding a mutex they take across this call deadlocks.
    [[nodiscard]] std::int32_t post(const QByteArray& command) override;

private:
    struct CallbackContext {
        std::recursive_mutex mutex;
        RuntimeBridge* bridge = nullptr;
    };
    /// The terminals, while one of the runtime's threads calls. The bridge and they stay until the call is over.
    struct CalledTerminals {
        std::unique_lock<std::recursive_mutex> held;
        TerminalEventSink* sink;

        explicit operator bool() const noexcept { return sink != nullptr; }
        TerminalEventSink* operator->() const noexcept { return sink; }
    };
    struct Backlog {
        int events = 0;
        qsizetype bytes = 0;
    };
    struct QueuedEvent {
        std::uint64_t dropGeneration = 0;
        QByteArray payload;
    };
    std::shared_ptr<CallbackContext> m_callbacks = std::make_shared<CallbackContext>();
    bool m_starting = false;
    bool m_catchUpAfterStart = false;
    bool m_hostForeground = false;
    QList<QueuedEvent> m_startupEvents;
    std::atomic<void*> m_handle { nullptr };
    TerminalEventSink* m_terminalSink = nullptr;
    std::atomic<std::uint64_t> m_activeGeneration { 0 };
    std::mutex m_queueMutex;
    std::uint64_t m_dropGeneration = 0;
    Backlog m_queued;
    Backlog m_dropped;
    std::uint64_t m_nextGeneration = 0;
    std::mutex m_videosMutex;
    QHash<QByteArray, std::shared_ptr<VideoSink>> m_videos;
    [[nodiscard]] Sent subscriptionCommand(const TerminalSubscription& subscription,
        std::int32_t (*command)(void*, const char*, const char*, std::uint64_t), QString operation) const;
    void queueEvent(const std::uint8_t* json, std::uintptr_t length);
    [[nodiscard]] bool dequeue(std::uint64_t generation, const QueuedEvent& event);
    void forgetQueue();
    void receiveQueued(std::uint64_t generation, const QueuedEvent& event);
    void catchUp(std::uint64_t generation);
    void deliverEvent(const QByteArray& payload);
    [[nodiscard]] static CalledTerminals calledTerminals(void* userdata) noexcept;
    static void runtimeEvent(const std::uint8_t* json, std::uintptr_t length, void* userdata) noexcept;
    static void terminalData(const char*, const char*, std::uint64_t, std::uint64_t, const std::uint8_t*,
        std::uintptr_t, void*) noexcept;
    static void terminalControl(
        const char*, const char*, std::uint64_t, const std::uint8_t*, std::uintptr_t, void*) noexcept;
    static void terminalConnectResult(const char*, const char*, std::uint64_t, std::int32_t, void*) noexcept;
    static std::int32_t terminalCheckpoint(const char*, const char*, std::uint64_t, std::uint64_t,
        std::uint16_t, std::uint16_t, bool, const std::uint8_t*, std::uintptr_t, void*) noexcept;
    static std::shared_ptr<VideoSink> videoSink(const char* pipe, void* userdata) noexcept;
    static std::int32_t videoFrame(const char*, const kodosi_video_frame_t*, void*) noexcept;
    static void videoMessage(const char*, const std::uint8_t*, std::uintptr_t, void*) noexcept;
    static void videoDetail(const char*, const kodosi_video_detail_t*, void*) noexcept;
    static void videoStale(const char*, bool, void*) noexcept;
    static void videoSound(const char*, std::uint32_t, const std::int16_t*, std::uintptr_t, void*) noexcept;
};

}
