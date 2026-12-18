#include "canvas/VideoDecoder.hpp"

#include <QAbstractVideoBuffer>
#include <QVideoFrame>

extern "C" {
#include <libavcodec/avcodec.h>
#include <libavutil/buffer.h>
#include <libavutil/frame.h>
#include <libavutil/hwcontext.h>
}

#include <climits>
#include <cstring>
#include <future>
#include <utility>

Q_LOGGING_CATEGORY(kodosiVideo, "kodosi.video")

namespace kodosi {
namespace {
constexpr int heldFrames = 3;

class DecodedBuffer final : public QAbstractVideoBuffer {
public:
    explicit DecodedBuffer(AVFrame* frame)
        : m_frame(frame)
    {
    }
    ~DecodedBuffer() override { av_frame_free(&m_frame); }

    [[nodiscard]] QVideoFrameFormat format() const override
    {
        QVideoFrameFormat format({ m_frame->width, m_frame->height },
            m_frame->format == AV_PIX_FMT_NV12 ? QVideoFrameFormat::Format_NV12 : QVideoFrameFormat::Format_YUV420P);
        format.setColorSpace(QVideoFrameFormat::ColorSpace_BT709);
        format.setColorRange(QVideoFrameFormat::ColorRange_Video);
        return format;
    }

    MapData map(QVideoFrame::MapMode mode) override
    {
        if (mode != QVideoFrame::ReadOnly)
            return {};
        MapData result;
        result.planeCount = m_frame->format == AV_PIX_FMT_NV12 ? 2 : 3;
        for (int i = 0; i < result.planeCount; ++i) {
            const int rows = i == 0 ? m_frame->height : (m_frame->height + 1) / 2;
            const int stride = m_frame->linesize[i];
            if (!m_frame->data[i] || stride <= 0 || rows <= 0 || stride > INT_MAX / rows)
                return {};
            result.data[i] = m_frame->data[i];
            result.bytesPerLine[i] = stride;
            result.dataSize[i] = stride * rows;
        }
        return result;
    }

private:
    AVFrame* m_frame;
};

AVPixelFormat chooseFormat(AVCodecContext* context, const AVPixelFormat* offered)
{
    for (const auto* format = offered; *format != AV_PIX_FMT_NONE; ++format) {
        if (*format == gpuPixelFormat())
            return *format;
    }
    return avcodec_default_get_format(context, offered);
}
}

VideoFrame::VideoFrame(AVFrame* frame)
    : m_frame(frame)
{
}

VideoFrame::~VideoFrame()
{
    av_frame_free(&m_frame);
}

QSize VideoFrame::size() const
{
    return m_frame ? QSize(m_frame->width, m_frame->height) : m_image.size();
}

bool VideoFrame::onGpu() const
{
    return m_frame && m_frame->hw_frames_ctx != nullptr;
}

bool VideoFrame::rasterize()
{
    if (m_frame->format != AV_PIX_FMT_NV12 && m_frame->format != AV_PIX_FMT_YUV420P && m_frame->format != AV_PIX_FMT_YUVJ420P)
        return false;
    QVideoFrame frame(std::make_unique<DecodedBuffer>(std::exchange(m_frame, nullptr)));
    m_image = frame.toImage();
    return !m_image.isNull();
}

std::shared_ptr<const VideoFrame> inMemory(const std::shared_ptr<const VideoFrame>& frame)
{
    if (!frame || !frame->onGpu())
        return frame;
    auto* copy = av_frame_alloc();
    if (copy == nullptr)
        return nullptr;
    if (av_hwframe_transfer_data(copy, frame->av(), 0) < 0) {
        av_frame_free(&copy);
        return nullptr;
    }
    return std::make_shared<VideoFrame>(copy);
}

VideoGpu::~VideoGpu()
{
    av_buffer_unref(&device);
}

std::shared_ptr<VideoGpu> videoGpu(std::chrono::milliseconds wait)
{
    // Leaked so that exit neither waits on a search stuck in a driver nor closes one whose statics are gone.
    static const auto* const search = [] {
        auto hint = videoGpuHint();
        return new std::shared_future<std::shared_ptr<VideoGpu>>(
            std::async(std::launch::async, findVideoGpu, std::move(hint)).share());
    }();
    return search->wait_for(wait) == std::future_status::ready ? search->get() : nullptr;
}

std::unique_ptr<VideoDecoder> VideoDecoder::open(VideoCodec codec, const std::shared_ptr<VideoGpu>& gpu)
{
    const auto* decoder = avcodec_find_decoder(codec == VideoCodec::Hevc ? AV_CODEC_ID_HEVC : AV_CODEC_ID_H264);
    if (decoder == nullptr)
        return nullptr;
    auto* context = avcodec_alloc_context3(decoder);
    if (context == nullptr)
        return nullptr;
    context->flags |= AV_CODEC_FLAG_LOW_DELAY;
    context->thread_type = FF_THREAD_SLICE;
    const bool onGpu = gpu && gpu->decodes(codec);
    if (onGpu) {
        context->hw_device_ctx = av_buffer_ref(gpu->device);
        context->get_format = chooseFormat;
        context->extra_hw_frames = heldFrames;
    }
    if (avcodec_open2(context, decoder, nullptr) < 0) {
        avcodec_free_context(&context);
        return nullptr;
    }
    return std::unique_ptr<VideoDecoder>(new VideoDecoder(context, codec, onGpu));
}

VideoDecoder::VideoDecoder(AVCodecContext* context, VideoCodec codec, bool onGpu)
    : m_context(context)
    , m_packet(av_packet_alloc())
    , m_codec(codec)
    , m_onGpu(onGpu)
{
}

VideoDecoder::~VideoDecoder()
{
    av_packet_free(&m_packet);
    avcodec_free_context(&m_context);
}

std::expected<std::shared_ptr<VideoFrame>, int> VideoDecoder::decode(QByteArrayView unit)
{
    if (m_packet == nullptr || unit.size() > INT_MAX)
        return std::unexpected(AVERROR(ENOMEM));
    if (const int made = av_new_packet(m_packet, static_cast<int>(unit.size())); made < 0)
        return std::unexpected(made);
    std::memcpy(m_packet->data, unit.data(), static_cast<size_t>(unit.size()));
    const int sent = avcodec_send_packet(m_context, m_packet);
    av_packet_unref(m_packet);
    if (sent < 0)
        return std::unexpected(sent);
    std::shared_ptr<VideoFrame> newest;
    for (;;) {
        auto* frame = av_frame_alloc();
        if (frame == nullptr)
            return std::unexpected(AVERROR(ENOMEM));
        const int received = avcodec_receive_frame(m_context, frame);
        if (received == AVERROR(EAGAIN) || received == AVERROR_EOF) {
            av_frame_free(&frame);
            return newest;
        }
        if (received < 0 || (frame->flags & AV_FRAME_FLAG_CORRUPT) != 0) {
            av_frame_free(&frame);
            return std::unexpected(received < 0 ? received : AVERROR_INVALIDDATA);
        }
        newest = std::make_shared<VideoFrame>(frame);
    }
}
}
