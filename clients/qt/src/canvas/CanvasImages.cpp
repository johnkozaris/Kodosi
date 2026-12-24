#include "canvas/CanvasImages.hpp"
#include "presentation/canvas/CanvasFiles.hpp"

#include <QBuffer>
#include <QImageReader>

#include <algorithm>

using namespace Qt::StringLiterals;

namespace kodosi {
CanvasImages::CanvasImages(CanvasFiles& files)
    : QQuickImageProvider(QQuickImageProvider::Image)
    , m_files(files)
{
}

QImage CanvasImages::requestImage(const QString& id, QSize* size, const QSize& requestedSize)
{
    const auto parts = id.split(u'/');
    QImage image;
    if (parts.size() == 2 && parts[0] == "item"_L1) {
        if (const auto content = m_files.published(parts[1].toInt())) {
            QBuffer buffer;
            buffer.setData(*content);
            QImageReader reader(&buffer);
            reader.setAutoTransform(true);
            const auto natural = reader.size();
            if (requestedSize.isValid() && natural.isValid()) {
                if (reader.format() == "svg") {
                    constexpr int maxSvgDimension = 2048;
                    const QSize capped(
                        std::min(requestedSize.width(), maxSvgDimension),
                        std::min(requestedSize.height(), maxSvgDimension));
                    reader.setScaledSize(natural.scaled(capped, Qt::KeepAspectRatio));
                } else if (natural.width() > requestedSize.width() || natural.height() > requestedSize.height()) {
                    reader.setScaledSize(natural.scaled(requestedSize, Qt::KeepAspectRatio));
                }
            }
            image = reader.read();
        }
    }
    if (size)
        *size = image.size();
    return image;
}
}
