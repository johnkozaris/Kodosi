#pragma once

#include <QImage>
#include <QRect>

class QQuickWindow;
class QSGTexture;

namespace kodosi {

/// A new texture with the picture, or nothing when the window cannot make one.
[[nodiscard]] QSGTexture* pictureTexture(QQuickWindow& window, const QImage& picture);
/// Sends the part of the picture that changed to its texture. False when the picture needs a new one.
[[nodiscard]] bool refreshTexture(QSGTexture* texture, const QImage& picture, QRect changed);

}
