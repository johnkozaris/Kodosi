#include "canvas/VideoStream.hpp"
#include "canvas/BrowserSound.hpp"

#include <kodosi_runtime.h>

#include <QtEndian>

#include <utility>

using namespace Qt::StringLiterals;

namespace kodosi {
namespace {
static_assert(static_cast<int>(VideoCodec::H264) == KODOSI_VIDEO_H264
    && static_cast<int>(VideoCodec::Hevc) == KODOSI_VIDEO_HEVC);
constexpr int mostWaitingStates = 64;
constexpr qsizetype mostWaitingStateBytes = 8 * 1024 * 1024;

QSize detailSize(QByteArrayView bytes)
{
    return { qFromBigEndian<quint16>(bytes.data() + 6), qFromBigEndian<quint16>(bytes.data() + 8) };
}

QRect detailRect(QByteArrayView bytes, qsizetype offset)
{
    const auto* r = bytes.data() + offset;
    return { qFromBigEndian<quint16>(r), qFromBigEndian<quint16>(r + 2), qFromBigEndian<quint16>(r + 4),
        qFromBigEndian<quint16>(r + 6) };
}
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

void VideoStream::detail(QByteArrayView update) noexcept
{
    if (update.size() < 10 || update[0] != 8)
        return;
    if (update[1] == 1 || update[1] == 2) {
        std::lock_guard lock(m_showing);
        m_damage = update.toByteArray();
        return;
    }
    if (update.size() <= 18)
        return;
    const QRect area = detailRect(update, 10);
    const auto size = detailSize(update);
    if (!QRect(QPoint(), size).contains(area) || qint64(area.width()) * area.height() > 65536)
        return;
    QRegion clip;
    qsizetype start = 18;
    if (update[1] == 3) {
        if (update.size() <= 20)
            return;
        start = 20 + 8 * qFromBigEndian<quint16>(update.data() + 18);
        if (start == 20 || start >= update.size())
            return;
        for (qsizetype at = 20; at < start; at += 8) {
            const QRect part = detailRect(update, at).translated(area.topLeft());
            if (!part.isValid() || !area.contains(part))
                return;
            clip += part;
        }
    } else if (update[1] != 0) {
        return;
    }
    auto pixels = QImage::fromData(update.sliced(start), "PNG");
    if (pixels.isNull() || pixels.size() != area.size())
        return;
    renew([&] {
        if (!m_pictured || m_size != size || m_shown.patches.size() >= 256)
            return false;
        m_shown.patches.append({ area, std::move(pixels), std::move(clip) });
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
    m_damage.clear();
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
        if (size != m_size || m_damage.size() < 10 || m_damage[1] != 1 || detailSize(m_damage) != size
            || m_shown.patches.size() + (m_damage.size() - 10) / 8 > 512) {
            m_shown.reset = true;
            m_shown.patches.clear();
        } else {
            for (qsizetype at = 10; at + 8 <= m_damage.size(); at += 8)
                m_shown.patches.append(Patch { detailRect(m_damage, at), {}, {} });
        }
        m_damage.clear();
        m_size = size;
        m_shown.frame = std::move(frame);
        m_shown.region = region;
        m_shown.stale.reset();
        m_pictured = true;
        return true;
    });
}
}
