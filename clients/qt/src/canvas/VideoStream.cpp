#include "canvas/VideoStream.hpp"
#include "canvas/BrowserSound.hpp"

#include <kodosi_runtime.h>

#include <utility>

using namespace Qt::StringLiterals;

namespace kodosi {
namespace {
static_assert(static_cast<int>(VideoCodec::H264) == KODOSI_VIDEO_H264
    && static_cast<int>(VideoCodec::Hevc) == KODOSI_VIDEO_HEVC);
constexpr int mostWaitingStates = 64;
constexpr qsizetype mostWaitingStateBytes = 8 * 1024 * 1024;
}

void VideoStream::renew(auto change)
{
    {
        std::lock_guard lock(m_showing);
        const bool waking = m_shown.empty();
        if (!change() || !waking)
            return;
    }
    emit pictureReady();
}

bool VideoStream::take(const Frame& frame) noexcept
{
    auto* decoder = decoderFor(frame.codec, frame.key);
    auto decoded = decoder != nullptr ? decoder->decode(frame.data)
                                      : std::expected<std::shared_ptr<VideoFrame>, int>(std::unexpect, 0);
    if (!decoded) {
        if (frame.key && decoder != nullptr && decoder->onGpu()) {
            if (const auto gpu = videoGpu(); gpu && !gpu->failed.exchange(true))
                qCWarning(kodosiVideo) << "This GPU cannot decode the stream, so video decodes in software";
        }
        m_decoder.reset();
        return false;
    }
    // The software scene graph cannot execute the YUV shader. Convert on the decoder thread.
    if (*decoded && software && !(*decoded)->rasterize())
        return false;
    if (*decoded)
        show(std::move(*decoded), frame.region);
    return true;
}

void VideoStream::detail(const Patch& patch) noexcept
{
    if (patch.kind != Patch::Kind::Exact) {
        std::lock_guard lock(m_showing);
        m_damage = patch;
        return;
    }
    auto pixels = QImage::fromData(patch.png, "PNG");
    if (pixels.isNull() || pixels.size() != patch.area.size())
        return;
    QRegion clip;
    for (const auto& part : patch.places)
        clip += part.translated(patch.area.topLeft());
    renew([&] {
        if (!m_pictured || m_size != patch.size || m_shown.overlays.size() >= 256)
            return false;
        m_shown.overlays.append({ patch.area, std::move(pixels), std::move(clip) });
        return true;
    });
}

void VideoStream::hand(QByteArrayView message) noexcept
{
    if (message == QByteArrayView(R"({"paint":true})")) {
        if (!m_paintPending.exchange(true))
            emit layerReady();
        return;
    }
    if (m_behind.load())
        return;
    if (const auto waiting = m_waitingStates.load(); waiting >= mostWaitingStates
        || (waiting > 0 && m_waitingStateBytes.load() > mostWaitingStateBytes - message.size())) {
        m_behind = true;
        m_stateGeneration.fetch_add(1);
        emit fellBehind();
        return;
    }
    m_waitingStates.fetch_add(1);
    m_waitingStateBytes.fetch_add(message.size());
    emit received(m_stateGeneration.load(), message.toByteArray());
}

bool VideoStream::tookState(quint64 generation, qsizetype bytes)
{
    m_waitingStates.fetch_sub(1);
    m_waitingStateBytes.fetch_sub(bytes);
    return generation == m_stateGeneration.load();
}

void VideoStream::stale(bool stale) noexcept
{
    renew([&] {
        if (!stale && !m_pictured)
            return false;
        m_shown.stale = stale;
        return true;
    });
}

void VideoStream::sound(std::uint32_t stream, std::span<const std::int16_t> samples) noexcept
{
    if (const auto listener = m_listener.load(); listener && listener->stream == stream && listener->push(samples))
        emit soundReady(stream);
}

VideoStream::Shown VideoStream::takeShown()
{
    std::lock_guard lock(m_showing);
    return std::exchange(m_shown, {});
}

void VideoStream::forget()
{
    m_decoder.reset();
    m_stateGeneration.fetch_add(1);
    m_behind = false;
    std::lock_guard lock(m_showing);
    m_shown = {};
    m_damage.reset();
    m_size = {};
    m_pictured = false;
}

VideoDecoder* VideoStream::decoderFor(quint8 wire, bool key)
{
    if (wire > static_cast<quint8>(VideoCodec::Hevc))
        return nullptr;
    const auto codec = static_cast<VideoCodec>(wire);
    const auto gpu = software ? nullptr : videoGpu();
    const bool current = m_decoder && m_decoder->codec() == codec && (!m_decoder->onGpu() || (gpu && gpu->decodes(codec)));
    if (!current && key)
        m_decoder = VideoDecoder::open(codec, gpu);
    else if (!current)
        return nullptr;
    return m_decoder.get();
}

void VideoStream::show(std::shared_ptr<const VideoFrame> frame, std::optional<QRectF> region)
{
    renew([&] {
        const auto size = frame->size();
        if (size != m_size || !m_damage || m_damage->kind != Patch::Kind::Clear || m_damage->size != size
            || m_shown.overlays.size() + m_damage->places.size() > 512) {
            m_shown.reset = true;
            m_shown.overlays.clear();
        } else {
            for (const auto& place : m_damage->places)
                m_shown.overlays.append(Overlay { place, {}, {} });
        }
        m_damage.reset();
        m_size = size;
        m_shown.frame = std::move(frame);
        m_shown.region = region;
        m_shown.stale.reset();
        m_pictured = true;
        return true;
    });
}
}
