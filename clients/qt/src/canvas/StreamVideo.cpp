#include "canvas/StreamVideo.hpp"
#include "canvas/BrowserSound.hpp"
#include "canvas/BrowserSurface.hpp"
#include "canvas/KeptFeeds.hpp"
#include "canvas/VideoNode.hpp"
#include "canvas/VideoStream.hpp"
#include "presentation/canvas/CanvasDocuments.hpp"
#include "presentation/canvas/CanvasModel.hpp"

#include <QJsonArray>
#include <QJsonDocument>
#include <QPainter>
#include <QQuickWindow>
#include <QSGTransformNode>

#include <chrono>
#include <utility>

using namespace Qt::StringLiterals;

namespace kodosi {
namespace {
constexpr char messageTag = 0;
constexpr std::chrono::milliseconds gpuWait { 500 };
constexpr int settleWait = 250;
}

StreamVideo::StreamVideo(const QString& key, QQuickItem* parent)
    : QQuickItem(parent)
    , m_key(key)
    , m_lastShowing(u"waiting"_s)
    , m_stream(std::make_shared<VideoStream>())
{
    setFlag(ItemHasContents);
    connect(m_stream.get(), &VideoStream::received, this, &StreamVideo::received, Qt::QueuedConnection);
    connect(m_stream.get(), &VideoStream::pictureReady, this, &StreamVideo::showPicture, Qt::QueuedConnection);
    connect(m_stream.get(), &VideoStream::soundReady, this, &StreamVideo::soundReady, Qt::QueuedConnection);
    connect(m_stream.get(), &VideoStream::fellBehind, this, &StreamVideo::fellBehind, Qt::QueuedConnection);
    if (m_key == "browser"_L1) {
        connect(m_stream.get(), &VideoStream::layerReady, this, [this] {
            m_stream->readingLayer();
            paintLayer();
        }, Qt::QueuedConnection);
        m_layerDeadline.setSingleShot(true);
        m_layerDeadline.setInterval(1500);
        connect(&m_layerDeadline, &QTimer::timeout, this, [this] {
            if (m_watching)
                watch(false);
        });
    }
    connect(this, &StreamVideo::restChanged, this, &QQuickItem::update);
    if (!m_stream->software)
        videoGpu();
    m_settle.setSingleShot(true);
    m_settle.setInterval(settleWait);
    connect(&m_settle, &QTimer::timeout, this, [this] {
        sendSize();
        settled();
    });
}

StreamVideo::~StreamVideo()
{
    keep();
    if (m_documents && !m_pipe.isEmpty())
        m_documents->close(m_pipe);
}

QObject* StreamVideo::documents() const
{
    return m_documents;
}

void StreamVideo::setDocuments(QObject* documents)
{
    m_documents = qobject_cast<CanvasDocuments*>(documents);
    if (!m_documents)
        return;
    connect(m_documents, &CanvasDocuments::opened, this, &StreamVideo::opened);
    connect(m_documents, &CanvasDocuments::lost, this, &StreamVideo::lost);
    connect(m_documents, &CanvasDocuments::closed, this, &StreamVideo::closed);
    join();
}

QObject* StreamVideo::canvas() const
{
    return m_canvas;
}

void StreamVideo::setCanvas(QObject* canvas)
{
    m_canvas = qobject_cast<CanvasModel*>(canvas);
    if (!m_canvas)
        return;
    connect(m_canvas, &CanvasModel::videoChosen, this, &StreamVideo::chosen);
    takeUp();
}

void StreamVideo::setSessionId(const QString& sessionId)
{
    if (sessionId == m_sessionId)
        return;
    keep();
    leave();
    m_sessionId = sessionId;
    forgetTerminal();
    takeUp();
    join();
}

void StreamVideo::chosen(const QString& sessionId, const QString& section)
{
    if (sessionId == m_sessionId && section == m_key && m_watching)
        watch();
}

void StreamVideo::forgetTerminal()
{
    m_problem.clear();
    m_region.reset();
    m_live = false;
    m_tookUp = false;
    if (m_frame || !m_pixels.isNull()) {
        m_pixels = {};
        m_changedRows = {};
        m_frame.reset();
        update();
    }
    forget();
    restate();
}

void StreamVideo::componentComplete()
{
    QQuickItem::componentComplete();
    takeUp();
    join();
}

void StreamVideo::keep()
{
    if (!std::exchange(m_tookUp, false) || !m_canvas || windowOnly())
        return;
    KeptFeeds::of(*m_canvas).keep(m_sessionId, m_key, { .still = m_frame, .region = m_region, .view = kept() });
}

void StreamVideo::takeUp()
{
    if (m_tookUp || !m_canvas || m_sessionId.isEmpty() || !isComponentComplete())
        return;
    m_tookUp = true;
    auto feed = KeptFeeds::of(*m_canvas).take(m_sessionId, m_key);
    if (!feed)
        return;
    resume(feed->view);
    if (feed->still && !m_frame) {
        m_frame = std::move(feed->still);
        m_pixels = m_frame->image();
        m_changedRows = m_pixels.rect();
        m_region = feed->region;
        update();
    }
    restate();
}

void StreamVideo::setWindowOnly(bool enabled)
{
    if (enabled && !isComponentComplete() && m_key == "screen"_L1)
        m_key = u"desktop-window"_s;
}

void StreamVideo::setActive(bool active)
{
    if (active == m_active)
        return;
    m_active = active;
    if (active)
        join();
    else
        pause();
}

void StreamVideo::setOffline(bool offline)
{
    if (offline == m_offline)
        return;
    m_offline = offline;
    if (!offline && !m_problem.isEmpty())
        retry();
    restate();
}

void StreamVideo::join()
{
    if (!m_active || !watchable() || !m_documents || m_sessionId.isEmpty() || !m_pipe.isEmpty()
        || !isComponentComplete())
        return;
    m_pipe = m_documents->openVideo(m_sessionId, m_key, m_stream);
    if (!m_pipe.isEmpty())
        setProblem({});
}

void StreamVideo::leave()
{
    if (m_documents && !m_pipe.isEmpty())
        m_documents->close(m_pipe);
    m_stream->forget();
    m_detail = {};
    m_changedDetail = {};
    m_pipe.clear();
    stopWatching();
    m_live = false;
    restate();
}

void StreamVideo::pause()
{
    leave();
    if (m_frame && m_frame->onGpu()) {
        copyIntoMemory(m_frame, *this, [this](const auto& picture, const auto& copy) {
            if (m_frame == picture && copy) {
                m_frame = copy;
                update();
            }
        });
    }
}

void StreamVideo::stale()
{
    m_live = false;
    restate();
}

void StreamVideo::opened(const QString& pipe)
{
    if (pipe != m_pipe)
        return;
    m_holding = false;
    setProblem({});
    seated();
    watch();
}

void StreamVideo::watch(bool allowLayer)
{
    const bool layer = allowLayer && m_key == "browser"_L1 && m_canvas && m_canvas->hostsSession(m_sessionId);
    if (!layer)
        stopLayer();
    else if (!m_layer && !m_layerDeadline.isActive())
        m_layerDeadline.start();
    m_sentSize = sizeMessage();
    m_watching = true;
    static bool waited = false;
    const auto gpu = m_stream->software ? nullptr
        : videoGpu(layer || std::exchange(waited, true) ? std::chrono::milliseconds {} : gpuWait);
    const auto decoder = [&gpu](const QString& codec, VideoCodec decoded) {
        return QJsonObject { { u"codec"_s, codec },
            { u"detail"_s, true },
            { u"hardware"_s, gpu && gpu->decodes(decoded) } };
    };
    post({ { u"type"_s, u"watch"_s },
        { u"size"_s, m_sentSize },
        { u"decoders"_s,
            QJsonArray { decoder(u"h264"_s, VideoCodec::H264),
                decoder(u"hevc"_s, VideoCodec::Hevc) } },
        { u"anchors"_s, true },
        { u"layer"_s, layer },
        { u"opened"_s, m_canvas && m_canvas->takeChoice(m_sessionId, m_key) } });
}

void StreamVideo::received(quint64 generation, const QByteArray& message)
{
    if (!m_stream->tookState(generation, message.size()))
        return;
    auto state = QJsonDocument::fromJson(message).object();
    if (windowOnly() && state.contains(u"control"_s)) {
        const auto writer = state.value(u"generation"_s).toInteger();
        if (writer != m_generation) {
            m_generation = writer;
            m_fresh = false;
            if (writer != m_authorized)
                m_holding = false;
            if (writer > 0) {
                QTimer::singleShot(400, this, [this, writer] {
                    if (writer == m_generation && !m_fresh)
                        post({ { u"type"_s, u"keyframe"_s } });
                });
            }
        }
    }
    if (m_key == "browser"_L1) {
        if (m_layer || m_layerDeadline.isActive())
            layerState(state);
        state.remove(u"layer"_s);
        state.remove(u"layerProcess"_s);
        state.remove(u"layerRevision"_s);
    }
    take(state);
}

void StreamVideo::listen(std::shared_ptr<BrowserSound> sound)
{
    m_stream->listen(std::move(sound));
}

void StreamVideo::stopWatching()
{
    m_fresh = false;
    m_generation = 0;
    stopLayer();
    if (std::exchange(m_watching, false))
        emit watchEnded();
}

void StreamVideo::stopLayer()
{
    m_layerDeadline.stop();
    m_layer.reset();
    m_layerRevision.reset();
}

void StreamVideo::layerState(const QJsonObject& state)
{
    if (!m_watching || !m_canvas || !m_canvas->hostsSession(m_sessionId)) {
        stopLayer();
        return;
    }
    const auto revision = state.value(u"layerRevision"_s).toInteger(-1);
    if (revision <= 0 || m_layerRevision == revision)
        return;
    const auto process = state.value(u"layerProcess"_s).toInteger();
    const auto context = state.value(u"layer"_s).toInteger(-1);
    if (process <= 0 || process > UINT32_MAX || context < 0 || context > UINT32_MAX || revision > UINT32_MAX)
        return;
    m_layer = BrowserSurface::open(
        static_cast<quint32>(process), static_cast<quint32>(context), static_cast<quint32>(revision));
    if (!m_layerDeadline.isActive())
        m_layerDeadline.start();
    if (!m_layer) {
        m_layerRevision.reset();
        return;
    }
    m_layerRevision = static_cast<quint32>(revision);
    paintLayer();
}

void StreamVideo::paintLayer()
{
    if (!m_layer)
        return;
    const auto changed = m_layer->read(m_pixels);
    if (changed.isEmpty())
        return;
    m_layerDeadline.stop();
    m_frame.reset();
    m_detail = {};
    m_changedDetail = {};
    m_region.reset();
    m_changedRows = (m_changedRows | changed) & m_pixels.rect();
    m_live = true;
    update();
    restate();
}

void StreamVideo::showPicture()
{
    auto [frame, region, stale, reset, overlays] = m_stream->takeShown();
    if (frame) {
        stopLayer();
        m_pixels = frame->image();
        m_changedRows = m_pixels.rect();
        const bool moved = region != m_region;
        m_frame = std::move(frame);
        m_region = region;
        m_live = true;
        m_fresh = true;
        update();
        if (moved)
            this->moved();
    }
    if (reset) {
        m_detail = {};
        m_changedDetail = {};
    }
    if (m_frame && !overlays.isEmpty()) {
        for (const auto& overlay : overlays) {
            if (m_detail.isNull()) {
                if (overlay.pixels.isNull())
                    continue;
                m_detail = QImage(m_frame->size(), QImage::Format_ARGB32_Premultiplied);
                m_detail.fill(Qt::transparent);
                m_changedDetail = m_detail.rect();
            }
            QPainter painter(&m_detail);
            painter.setCompositionMode(QPainter::CompositionMode_Source);
            if (!overlay.clip.isEmpty())
                painter.setClipRegion(overlay.clip);
            if (overlay.pixels.isNull())
                painter.fillRect(overlay.rect, Qt::transparent);
            else
                painter.drawImage(overlay.rect.topLeft(), overlay.pixels);
            m_changedDetail |= overlay.rect;
        }
        update();
    }
    if (stale && !m_layer)
        m_live = !*stale;
    restate();
}

void StreamVideo::lost(const QString& pipe, const QString& reason)
{
    if (pipe != m_pipe)
        return;
    stopWatching();
    m_live = false;
    setProblem(reason);
    restate();
}

void StreamVideo::closed(const QString& pipe, const QString& reason)
{
    if (pipe != m_pipe)
        return;
    m_stream->forget();
    m_pipe.clear();
    stopWatching();
    m_live = false;
    setProblem(reason);
    restate();
}

void StreamVideo::retry()
{
    leave();
    setProblem({});
    join();
}

void StreamVideo::fellBehind()
{
    if (m_documents && !m_pipe.isEmpty()) {
        stopWatching();
        m_documents->renew(m_pipe);
    }
    m_stream->caughtUp();
}

QString StreamVideo::showing() const
{
    if (const auto reason = away(); !reason.isEmpty())
        return reason;
    if (!m_problem.isEmpty())
        return u"failed"_s;
    if (m_frame || !m_pixels.isNull())
        return m_live ? u"live"_s : u"resting"_s;
    return u"waiting"_s;
}

QString StreamVideo::away() const
{
    return m_offline ? u"offline"_s : QString();
}

void StreamVideo::restate()
{
    if (auto now = showing(); now != m_lastShowing) {
        m_lastShowing = std::move(now);
        emit showingChanged();
    }
}

void StreamVideo::setProblem(const QString& problem)
{
    if (problem == m_problem)
        return;
    m_problem = problem;
    if (!problem.isEmpty())
        qCWarning(kodosiVideo).noquote() << "A canvas video stopped:" << problem;
    m_lastShowing = showing();
    emit showingChanged();
}

void StreamVideo::post(const QJsonObject& message, bool motion)
{
    if (!m_documents || m_pipe.isEmpty())
        return;
    QByteArray bytes(1, messageTag);
    bytes += QJsonDocument(message).toJson(QJsonDocument::Compact);
    m_documents->sendVideo(m_pipe, bytes, motion);
}

QSize StreamVideo::pictureSize() const
{
    return m_frame ? m_frame->size() : m_pixels.size();
}

QRectF StreamVideo::pictureRect() const
{
    const auto picture = QSizeF(pictureSize()).scaled(size(), Qt::KeepAspectRatio);
    return QRectF(QPointF((width() - picture.width()) / 2, (height() - picture.height()) / 2), picture);
}

QSGNode* StreamVideo::updatePaintNode(QSGNode* node, UpdatePaintNodeData*)
{
    if (!window() || (m_pixels.isNull() && (!m_frame || m_stream->software))) {
        delete node;
        return nullptr;
    }
    // The software renderer only caches inherited transforms on state nodes, not plain QSGNodes.
    if (!node)
        node = new QSGTransformNode;
    auto* base = node->firstChild();
    if (!m_pixels.isNull()) {
        base = BrowserSurface::draw(*window(), base, m_pixels, std::exchange(m_changedRows, {}), pictureRect(), 1.0 - 0.5 * m_rest);
        if (!base) {
            delete node;
            return nullptr;
        }
    } else {
        auto* video = dynamic_cast<VideoNode*>(base);
        if (!video) {
            delete base;
            base = video = new VideoNode;
        }
        video->show(m_frame, pictureRect(), static_cast<float>(m_rest));
    }
    if (!base->parent())
        node->prependChildNode(base);
    if (m_detail.isNull()) {
        delete base->nextSibling();
    } else if (auto* overlay = BrowserSurface::draw(*window(), base->nextSibling(), m_detail,
                   std::exchange(m_changedDetail, {}), pictureRect(), 1.0 - m_rest);
               overlay && !overlay->parent()) {
        node->appendChildNode(overlay);
    }
    return node;
}

void StreamVideo::geometryChange(const QRectF& next, const QRectF& previous)
{
    QQuickItem::geometryChange(next, previous);
    if (next.size() != previous.size())
        m_settle.start();
    update();
}

void StreamVideo::itemChange(ItemChange change, const ItemChangeData& value)
{
    QQuickItem::itemChange(change, value);
    if (change == ItemDevicePixelRatioHasChanged) {
        m_settle.start();
        update();
    }
}
}
