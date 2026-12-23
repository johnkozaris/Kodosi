#pragma once

#include "canvas/VideoDecoder.hpp"

#include <QCoreApplication>
#include <QHash>
#include <QObject>
#include <QPointer>
#include <QRectF>
#include <QStringList>
#include <QThreadPool>
#include <QVariantMap>

#include <memory>
#include <optional>
#include <utility>

namespace kodosi {
class CanvasModel;

/// Copies a picture out of the graphics card on another thread, and gives it to the owner if that is still there.
template <typename Done>
void copyIntoMemory(std::shared_ptr<const VideoFrame> frame, QObject& owner, Done done)
{
    QThreadPool::globalInstance()->start([owner = QPointer(&owner), frame = std::move(frame), done = std::move(done)] {
        auto copy = inMemory(frame);
        QMetaObject::invokeMethod(QCoreApplication::instance(), [owner, frame, copy = std::move(copy), done] {
            if (owner)
                done(frame, copy);
        });
    });
}

/// The last picture of each video that was shown, for when somebody comes back to it.
class KeptFeeds final : public QObject {
    Q_OBJECT

public:
    struct Feed {
        std::shared_ptr<const VideoFrame> still;
        std::optional<QRectF> region;
        QVariantMap view;
    };

    [[nodiscard]] static KeptFeeds& of(CanvasModel& canvas);
    void keep(const QString& sessionId, const QString& key, Feed feed);
    [[nodiscard]] std::optional<Feed> take(const QString& sessionId, const QString& key);

private:
    explicit KeptFeeds(CanvasModel& canvas);
    [[nodiscard]] static QString feedId(const QString& sessionId, const QString& key) { return sessionId + u'\n' + key; }
    void prune();
    void fit();

    CanvasModel& m_canvas;
    QHash<QString, Feed> m_feeds;
    QStringList m_order;
};
}
