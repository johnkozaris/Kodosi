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

/// Takes what the runtime says of one view of a terminal, on the runtime's own threads.
class TerminalSink {
public:
    struct Checkpoint {
        std::uint16_t rows = 0;
        std::uint16_t columns = 0;
        bool console = false;
        QByteArrayView snapshot;
    };
    virtual ~TerminalSink() = default;
    /// The whole screen, in place of what was there. False when it cannot be shown.
    [[nodiscard]] virtual bool restore(const Checkpoint& checkpoint) noexcept = 0;
    virtual void data(QByteArrayView bytes) noexcept = 0;
    virtual void control(QByteArrayView json) noexcept = 0;
    virtual void connected(std::int32_t result) noexcept = 0;

    /// The number that the runtime knows the view by.
    const std::uint64_t view = next();

private:
    [[nodiscard]] static std::uint64_t next();
};

/// What a terminal view asks of the runtime.
class TerminalChannel : public CommandSink {
public:
    using CommandSink::CommandSink;

    /// Shows a session's terminal in one more view.
    [[nodiscard]] virtual Sent connectTerminal(const QString& sessionId, std::shared_ptr<TerminalSink> sink) = 0;
    virtual void disconnectTerminal(std::uint64_t view) = 0;
    [[nodiscard]] virtual Sent sendTerminalInput(std::uint64_t view, QByteArrayView bytes) = 0;
};

class RuntimeBridge : public TerminalChannel, public VideoWatcher {
    Q_OBJECT
public:
    using Started = std::expected<void, StartFailure>;

    explicit RuntimeBridge(QObject* parent = nullptr);
    ~RuntimeBridge() override;
    RuntimeBridge(const RuntimeBridge&) = delete;
    RuntimeBridge& operator=(const RuntimeBridge&) = delete;

    [[nodiscard]] bool isRunning() const noexcept;
    [[nodiscard]] bool hostForeground() const noexcept { return m_hostForeground; }
    virtual void startAsync(std::function<void(Started)> completion);
    virtual void stop() noexcept;
    virtual void quit(bool update) noexcept;
    virtual void stopHostAsync(StopPolicy policy, std::function<void(HostStop)> completion);
    void watch(const QString& pipe, std::shared_ptr<VideoSink> sink) override;
    void unwatch(const QString& pipe) override;
    [[nodiscard]] Sent connectTerminal(const QString& sessionId, std::shared_ptr<TerminalSink> sink) override;
    void disconnectTerminal(std::uint64_t view) override;
    [[nodiscard]] Sent sendTerminalInput(std::uint64_t view, QByteArrayView bytes) override;

signals:
    void runningChanged(bool running);
    void hostForegroundChanged();

protected:
    [[nodiscard]] std::int32_t post(const QByteArray& command) override;

private:
    /// What the runtime's threads find when they call. The runtime can also call back while the app calls it, so nobody calls it
    /// with the mutex held.
    struct CallbackContext {
        std::mutex mutex;
        RuntimeBridge* bridge = nullptr;
        QHash<QByteArray, std::shared_ptr<VideoSink>> videos;
        QHash<std::uint64_t, std::shared_ptr<TerminalSink>> terminals;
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
    std::atomic<std::uint64_t> m_activeGeneration { 0 };
    std::mutex m_queueMutex;
    std::uint64_t m_dropGeneration = 0;
    Backlog m_queued;
    Backlog m_dropped;
    std::uint64_t m_nextGeneration = 0;
    void queueEvent(const std::uint8_t* json, std::uintptr_t length);
    [[nodiscard]] bool dequeue(std::uint64_t generation, const QueuedEvent& event);
    void forgetQueue();
    void receiveQueued(std::uint64_t generation, const QueuedEvent& event);
    void catchUp(std::uint64_t generation);
    void deliverEvent(const QByteArray& payload);
    static void runtimeEvent(const std::uint8_t* json, std::uintptr_t length, void* userdata) noexcept;
    static std::shared_ptr<TerminalSink> terminalSink(std::uint64_t view, void* userdata) noexcept;
    static void terminalData(std::uint64_t, const std::uint8_t*, std::uintptr_t, void*) noexcept;
    static void terminalControl(std::uint64_t, const std::uint8_t*, std::uintptr_t, void*) noexcept;
    static void terminalConnectResult(std::uint64_t, std::int32_t, void*) noexcept;
    static std::int32_t terminalCheckpoint(
        std::uint64_t, std::uint16_t, std::uint16_t, bool, const std::uint8_t*, std::uintptr_t, void*) noexcept;
    static std::shared_ptr<VideoSink> videoSink(const char* pipe, void* userdata) noexcept;
    static std::int32_t videoFrame(const char*, const kodosi_video_frame_t*, void*) noexcept;
    static void videoMessage(const char*, const std::uint8_t*, std::uintptr_t, void*) noexcept;
    static void videoDetail(const char*, const kodosi_video_detail_t*, void*) noexcept;
    static void videoStale(const char*, bool, void*) noexcept;
    static void videoSound(const char*, std::uint32_t, const std::int16_t*, std::uintptr_t, void*) noexcept;
};

}
