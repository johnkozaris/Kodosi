#pragma once

#include <QByteArray>
#include <QIODevice>
#include <QSize>
#include <QString>
#include <QStringList>

#include <functional>
#include <memory>
#include <optional>

class QImage;
class QMimeData;

namespace kodosi {

using PictureSource = std::function<std::unique_ptr<QIODevice>()>;

[[nodiscard]] PictureSource pictureIn(const QMimeData& mime);

[[nodiscard]] QString agentPictureFile();

[[nodiscard]] std::optional<qint64> readyPicture(QIODevice& source, const QString& file);

void removePictureFiles(QStringList files);

[[nodiscard]] QByteArray pngBytes(const QImage& image);

/// A picture that every web view can show, upright.
struct WebPicture {
    QString type;
    QByteArray data;
    QSize size;
};
/// It keeps at most as many pixels as a square of 4096, which is larger than any window. So a long picture stays sharp.
[[nodiscard]] std::optional<WebPicture> webPicture(const QByteArray& picture);

[[nodiscard]] QString unreadablePicture();

[[nodiscard]] QString unreadableFile();

}
