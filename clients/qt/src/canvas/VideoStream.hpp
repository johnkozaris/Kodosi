#pragma once

#include "canvas/VideoDecoder.hpp"
#include "runtime/RuntimeBridge.hpp"

#include <QImage>
#include <QObject>
#include <QQuickWindow>
#include <QRect>
#include <QRegion>

#include <atomic>
#include <memory>
#include <mutex>
#include <optional>

namespace kodosi {
class BrowserSound;

/// Decodes a video on the thread that brings it, and keeps the newest picture until the view takes it.
class VideoStream final : public QObject, public VideoSink {
    Q_OBJECT

public:
    /// What lies over the picture at a place, or nothing any more.
    struct Overlay {
        QRect rect;
        QImage pixels;
        QRegion clip;
    };
    /// What is new since the view looked last.
    struct Shown {
        std::shared_ptr<const VideoFrame> frame;
        std::optional<QRectF> region;
        std::optional<bool> stale;
        bool reset = false;
        QList<Overlay> overlays;

        [[nodiscard]] bool empty() const { return !frame && !stale && overlays.isEmpty(); }
    };

    const bool software = QQuickWindow::sceneGraphBackend() == QLatin1StringView("software");

    bool take(const Frame& frame) noexcept override;
    void detail(const Patch& patch) noexcept override;
    void hand(QByteArrayView message) noexcept override;
    void stale(bool stale) noexcept override;
    void sound(std::uint32_t stream, std::span<const std::int16_t> samples) noexcept override;

    void listen(std::shared_ptr<BrowserSound> sound) { m_listener.store(std::move(sound)); }
    [[nodiscard]] Shown takeShown();
    void forget();
    void readingLayer() { m_paintPending = false; }
    /// Whether nothing was forgotten since a message of this generation came.
    [[nodiscard]] bool current(quint64 generation) const { return generation == m_generation.load(); }

signals:
    void received(quint64 generation, const QByteArray& message);
    void pictureReady();
    void layerReady();
    void soundReady(quint32 stream);

private:
    [[nodiscard]] VideoDecoder* decoderFor(quint8 wire, bool key);
    void show(std::shared_ptr<const VideoFrame> frame, std::optional<QRectF> region);
    /// Changes what is new, and wakes the view if it knows of nothing yet.
    void renew(auto change);

    std::atomic<std::shared_ptr<BrowserSound>> m_listener;
    std::unique_ptr<VideoDecoder> m_decoder;
    std::mutex m_showing;
    Shown m_shown;
    /// What belongs to the picture that is being decoded.
    std::optional<Patch> m_damage;
    QSize m_size;
    bool m_pictured = false;
    std::atomic<bool> m_paintPending { false };
    std::atomic<quint64> m_generation { 0 };
};
}
