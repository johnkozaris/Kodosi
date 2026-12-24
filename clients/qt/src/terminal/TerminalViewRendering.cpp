#include "scene/PictureTexture.hpp"
#include "terminal/TerminalView.hpp"

#include <QQuickWindow>
#include <QSGSimpleTextureNode>
#include <QSGTexture>

#include <algorithm>

namespace kodosi {

QSGNode* TerminalView::updatePaintNode(QSGNode* old, UpdatePaintNodeData*)
{
    auto* node = static_cast<QSGSimpleTextureNode*>(old);
    const auto nothing = [&] {
        forgetRaster();
        delete node;
        return nullptr;
    };
    if (!m_frame || !window() || size().isEmpty())
        return nothing();
    const auto ratio = window()->effectiveDevicePixelRatio();
    const auto scale = viewportScale();
    const TerminalRasterizer::Options options { .palette = m_palette,
        .overlay = { .preedit = m_preedit, .column = m_frame->cursor.column, .row = m_frame->cursor.row },
        .lineHeight = m_settings.lineHeight, .cursorPhaseVisible = m_cursorPhaseVisible };
    std::optional<QRect> changed;
    if (m_renderedFrame && !m_renderedImage.isNull() && qFuzzyCompare(m_renderedImage.devicePixelRatio(), ratio) && m_renderedFont == m_font)
        changed = TerminalRasterizer::repaintChangedRows(m_renderedImage, *m_renderedFrame, m_renderedOptions, *m_frame, m_font, options);
    if (!changed) {
        m_renderedImage = TerminalRasterizer::render(*m_frame, m_font, ratio, options);
        if (m_renderedImage.isNull())
            return nothing();
        changed = m_renderedImage.rect();
    }
    m_renderedFrame = m_frame;
    m_renderedOptions = options;
    m_renderedFont = m_font;
    if (!node || !changed->isEmpty() || !qFuzzyCompare(m_renderedViewportScale, scale)) {
        auto picture = m_renderedImage;
        if (scale < 1) {
            picture = picture.scaled(QSize(std::max(1, qRound(picture.width() * scale)), std::max(1, qRound(picture.height() * scale))),
                Qt::IgnoreAspectRatio, Qt::SmoothTransformation);
            changed = picture.rect();
        }
        if (node && refreshTexture(node->texture(), picture, *changed)) {
            node->markDirty(QSGNode::DirtyMaterial);
        } else {
            auto* texture = pictureTexture(*window(), picture);
            if (!texture)
                return nothing();
            if (!node) {
                node = new QSGSimpleTextureNode;
                node->setOwnsTexture(true);
            }
            node->setTexture(texture);
        }
        m_renderedViewportScale = scale;
    }
    node->setRect(QRectF(QPointF {}, gridSize() * scale));
    node->setFiltering(scale == 1 ? QSGTexture::Nearest : QSGTexture::Linear);
    return node;
}

void TerminalView::forgetRaster()
{
    m_renderedFrame.reset();
    m_renderedImage = {};
}

}
