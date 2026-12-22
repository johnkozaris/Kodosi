#include "terminal/TerminalView.hpp"

#include "logging/PerformanceSpan.hpp"

#include <QQuickWindow>
#include <QSGSimpleTextureNode>
#include <QSGTexture>

#include <algorithm>

using namespace Qt::StringLiterals;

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
    const bool sameRaster = m_renderedFrame && !m_renderedImage.isNull() && qFuzzyCompare(m_renderedDevicePixelRatio, ratio)
        && m_renderedFont == m_font;
    if (!node || !sameRaster || m_renderedFrame != m_frame || m_renderedOptions != options
        || !qFuzzyCompare(m_renderedViewportScale, scale)) {
        ScopedPerformanceSpan span(u"frame.raster"_s, 16);
        if (!sameRaster
            || !TerminalRasterizer::repaintChangedRows(m_renderedImage, *m_renderedFrame, m_renderedOptions, *m_frame, m_font, options))
            m_renderedImage = TerminalRasterizer::render(*m_frame, m_font, ratio, options);
        auto image = m_renderedImage;
        if (scale < 1 && !image.isNull())
            image = image.scaled(QSize(std::max(1, qRound(image.width() * scale)), std::max(1, qRound(image.height() * scale))),
                Qt::IgnoreAspectRatio, Qt::SmoothTransformation);
        auto* texture = image.isNull() ? nullptr
                                       : window()->createTextureFromImage(image, m_frame->background.alpha() == 255
                                                 ? QQuickWindow::TextureIsOpaque
                                                 : QQuickWindow::TextureHasAlphaChannel);
        if (!texture) {
            span.setOutcome(u"failed"_s);
            return nothing();
        }
        if (!node) {
            node = new QSGSimpleTextureNode;
            node->setOwnsTexture(true);
        }
        node->setTexture(texture);
        m_renderedFrame = m_frame;
        m_renderedOptions = options;
        m_renderedDevicePixelRatio = ratio;
        m_renderedViewportScale = scale;
        m_renderedFont = m_font;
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
