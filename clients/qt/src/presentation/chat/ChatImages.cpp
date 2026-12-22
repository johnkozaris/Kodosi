#include "presentation/chat/ChatImages.hpp"
#include "presentation/chat/SessionChat.hpp"

#include <QCache>
#include <QImage>
#include <QImageIOHandler>
#include <QImageReader>
#include <QMutex>
#include <QMutexLocker>
#include <QPainter>
#include <QPainterPath>
#include <QQuickImageResponse>
#include <QQuickTextureFactory>
#include <QThreadPool>
#include <QUrlQuery>

#include <algorithm>
#include <atomic>
#include <memory>
#include <optional>
#include <utility>

namespace kodosi {

class DecodedPictures {
public:
    QMutex mutex;
    QCache<QString, QImage> images { qsizetype(32) << 20 };
    std::atomic<quint64> account = 0;
};

namespace {

struct AskedPicture {
    QString sessionId;
    QString name;
    bool smallCopy = false;
    QSize size;
    std::optional<qreal> corner;

    [[nodiscard]] QString key() const
    {
        return QStringLiteral("%1/%2/%3/%4x%5/%6")
            .arg(sessionId, name, smallCopy ? QStringLiteral("small") : QStringLiteral("full"))
            .arg(size.width())
            .arg(size.height())
            .arg(corner ? QString::number(*corner) : QStringLiteral("fit"));
    }
};

std::optional<AskedPicture> askedPicture(const QString& id, const QSize& size)
{
    const auto query = id.indexOf(u'?');
    const auto parts = (query < 0 ? id : id.first(query)).split(u'/');
    if (parts.size() != 3 || parts.at(0).isEmpty() || parts.at(2).isEmpty()
        || (parts.at(1) != QStringLiteral("small") && parts.at(1) != QStringLiteral("full")))
        return std::nullopt;
    AskedPicture asked { .sessionId = parts.at(0), .name = parts.at(2), .smallCopy = parts.at(1) == QStringLiteral("small"),
        .size = size, .corner = std::nullopt };
    if (query >= 0) {
        bool number = false;
        const auto corner = QUrlQuery(id.sliced(query + 1)).queryItemValue(QStringLiteral("corner")).toDouble(&number);
        if (number && corner >= 0)
            asked.corner = std::min(corner, 0.5);
    }
    return asked;
}

void roundCorners(QImage& picture, qreal radius)
{
    picture.convertTo(QImage::Format_ARGB32_Premultiplied);
    const QRectF area(picture.rect());
    QPainterPath corners;
    corners.setFillRule(Qt::OddEvenFill);
    corners.addRect(area);
    corners.addRoundedRect(area, radius, radius);
    QPainter painter(&picture);
    painter.setRenderHint(QPainter::Antialiasing);
    painter.setCompositionMode(QPainter::CompositionMode_DestinationOut);
    painter.fillPath(corners, Qt::black);
}

QImage readPicture(const QString& file, const QSize& size, std::optional<qreal> corner)
{
    QImageReader reader(file);
    reader.setAutoTransform(true);
    const auto stored = reader.size();
    const bool turned = reader.transformation().testFlag(QImageIOHandler::TransformationRotate90);
    const auto upright = turned ? stored.transposed() : stored;
    const bool framed = !size.isEmpty();
    if (framed && !upright.isEmpty()) {
        const auto needed = upright.scaled(size, corner ? Qt::KeepAspectRatioByExpanding : Qt::KeepAspectRatio);
        if (!needed.isEmpty() && needed.width() < upright.width())
            reader.setScaledSize(turned ? needed.transposed() : needed);
    }
    auto picture = reader.read();
    if (picture.isNull() || !corner || !framed)
        return picture;
    const auto middle = size.scaled(picture.size(), Qt::KeepAspectRatio);
    if (middle.isEmpty())
        return picture;
    if (middle != picture.size())
        picture = picture.copy(QRect(QPoint((picture.width() - middle.width()) / 2, (picture.height() - middle.height()) / 2), middle));
    if (*corner > 0)
        roundCorners(picture, *corner * std::min(middle.width(), middle.height()));
    return picture;
}

class ChatImageResponse;

struct ResponseRelay {
    std::shared_ptr<DecodedPictures> cache;
    quint64 account;
    std::atomic_bool cancelled = false;
    ChatImageResponse* response = nullptr;

    [[nodiscard]] bool current() const { return !cancelled && cache->account == account; }
    void deliver(QImage picture = {});
};

class ChatImageResponse final : public QQuickImageResponse {
public:
    explicit ChatImageResponse(const std::shared_ptr<ResponseRelay>& relay)
        : m_relay(relay)
    {
        relay->response = this;
    }

    ~ChatImageResponse() override
    {
        cancel();
        const QMutexLocker lock(&m_relay->cache->mutex);
        m_relay->response = nullptr;
    }

    void give(QImage picture)
    {
        if (m_relay->current())
            m_picture = std::move(picture);
        emit finished();
    }
    void cancel() override { m_relay->cancelled = true; }
    [[nodiscard]] QQuickTextureFactory* textureFactory() const override
    {
        return m_picture.isNull() ? nullptr : QQuickTextureFactory::textureFactoryForImage(m_picture);
    }
    [[nodiscard]] QString errorString() const override
    {
        return m_picture.isNull() ? QStringLiteral("The chat did not give this picture.") : QString {};
    }

private:
    QImage m_picture;
    std::shared_ptr<ResponseRelay> m_relay;
};

void ResponseRelay::deliver(QImage picture)
{
    // Protect the pointer only until Qt has queued the call. Destruction cancels
    // the queued call and a finished handler is free to destroy its response.
    const QMutexLocker lock(&cache->mutex);
    if (response)
        QMetaObject::invokeMethod(response, [to = response, picture = std::move(picture)]() mutable {
            to->give(std::move(picture));
        }, Qt::QueuedConnection);
}

}

ChatImages::ChatImages(SessionChats& chats)
    : m_chats(chats)
    , m_decoded(std::make_shared<DecodedPictures>())
{
}

ChatImages::~ChatImages() = default;

void ChatImages::clear()
{
    const QMutexLocker lock(&m_decoded->mutex);
    ++m_decoded->account;
    m_decoded->images.clear();
}

QQuickImageResponse* ChatImages::requestImageResponse(const QString& id, const QSize& requestedSize)
{
    const auto relay = std::make_shared<ResponseRelay>(m_decoded, m_decoded->account.load());
    auto* response = new ChatImageResponse(relay);
    const auto asked = askedPicture(id, requestedSize);
    if (!asked) {
        response->give({});
        return response;
    }
    if (asked->smallCopy) {
        QMutexLocker lock(&m_decoded->mutex);
        if (const auto* cached = m_decoded->images.object(asked->key())) {
            auto picture = *cached;
            lock.unlock();
            response->give(std::move(picture));
            return response;
        }
    }
    QMetaObject::invokeMethod(&m_chats, [chats = &m_chats, asked = *asked, relay] {
        if (!relay->current())
            return relay->deliver();
        chats->pictureFile(asked.sessionId, asked.name, asked.smallCopy, [asked, relay](const QString& file) {
            if (file.isEmpty() || !relay->current())
                return relay->deliver();
            QThreadPool::globalInstance()->start([asked, relay, file] {
                if (!relay->current())
                    return relay->deliver();
                auto picture = readPicture(file, asked.size, asked.corner);
                if (asked.smallCopy && !picture.isNull()) {
                    const QMutexLocker lock(&relay->cache->mutex);
                    if (relay->current())
                        relay->cache->images.insert(asked.key(), new QImage(picture), picture.sizeInBytes());
                }
                relay->deliver(std::move(picture));
            });
        });
    }, Qt::QueuedConnection);
    return response;
}

}
