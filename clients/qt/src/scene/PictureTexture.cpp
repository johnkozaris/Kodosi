#include "scene/PictureTexture.hpp"

#include <QQuickWindow>
#include <QSGTexture>
#include <rhi/qrhi.h>

#include <memory>
#include <optional>
#include <utility>

namespace kodosi {
namespace {

/// How a graphics card names the order of colors in the picture.
std::optional<QRhiTexture::Format> formatOf(const QImage& picture)
{
    switch (picture.format()) {
    case QImage::Format_RGB32:
    case QImage::Format_ARGB32_Premultiplied:
        return QRhiTexture::BGRA8;
    case QImage::Format_RGBX8888:
    case QImage::Format_RGBA8888_Premultiplied:
        return QRhiTexture::RGBA8;
    default:
        return std::nullopt;
    }
}

class PictureTexture final : public QSGTexture {
public:
    PictureTexture(std::unique_ptr<QRhiTexture> texture, const QImage& picture)
        : m_texture(std::move(texture))
        , m_picture(picture)
        , m_changed(picture.rect())
        , m_transparent(picture.hasAlphaChannel())
    {
    }

    [[nodiscard]] qint64 comparisonKey() const override
    {
        return static_cast<qint64>(reinterpret_cast<quintptr>(m_texture.get()));
    }
    [[nodiscard]] QRhiTexture* rhiTexture() const override { return m_texture.get(); }
    [[nodiscard]] QSize textureSize() const override { return m_texture->pixelSize(); }
    [[nodiscard]] bool hasAlphaChannel() const override { return m_transparent; }
    [[nodiscard]] bool hasMipmaps() const override { return false; }

    [[nodiscard]] bool stage(const QImage& picture, QRect changed)
    {
        if (picture.size() != textureSize() || formatOf(picture) != m_texture->format() || picture.hasAlphaChannel() != m_transparent)
            return false;
        m_picture = picture;
        m_changed |= changed;
        return true;
    }

    void commitTextureOperations(QRhi*, QRhiResourceUpdateBatch* updates) override
    {
        // The picture goes back to its painter, which would copy it otherwise.
        const auto picture = std::exchange(m_picture, {});
        const auto changed = std::exchange(m_changed, {});
        if (changed.isEmpty())
            return;
        QRhiTextureSubresourceUploadDescription upload(picture);
        upload.setSourceTopLeft(changed.topLeft());
        upload.setSourceSize(changed.size());
        upload.setDestinationTopLeft(changed.topLeft());
        updates->uploadTexture(m_texture.get(), QRhiTextureUploadEntry(0, 0, upload));
    }

private:
    std::unique_ptr<QRhiTexture> m_texture;
    QImage m_picture;
    QRect m_changed;
    bool m_transparent;
};

}

QSGTexture* pictureTexture(QQuickWindow& window, const QImage& picture)
{
    auto* rhi = window.rhi();
    if (const auto format = formatOf(picture); rhi && format && !picture.isNull() && rhi->isTextureFormatSupported(*format)) {
        if (std::unique_ptr<QRhiTexture> texture(rhi->newTexture(*format, picture.size())); texture && texture->create())
            return new PictureTexture(std::move(texture), picture);
    }
    return window.createTextureFromImage(picture);
}

bool refreshTexture(QSGTexture* texture, const QImage& picture, QRect changed)
{
    auto* current = dynamic_cast<PictureTexture*>(texture);
    return current && current->stage(picture, changed);
}

}
