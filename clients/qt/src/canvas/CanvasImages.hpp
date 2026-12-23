#pragma once

#include <QQuickImageProvider>

namespace kodosi {
class CanvasFiles;

class CanvasImages final : public QQuickImageProvider {
public:
    explicit CanvasImages(CanvasFiles& files);

    QImage requestImage(const QString& id, QSize* size, const QSize& requestedSize) override;

private:
    CanvasFiles& m_files;
};
}
