#include "terminal/TerminalView.hpp"
#include "logging/PerformanceSpan.hpp"

#include <QQuickWindow>
#include <QSGSimpleTextureNode>
#include <QSGTexture>

#include <algorithm>

using namespace Qt::StringLiterals;

namespace kodosi {

QSGNode* TerminalView::updatePaintNode(
    QSGNode* oldNode,
    UpdatePaintNodeData* updateData)
{
    Q_UNUSED(updateData);
    auto* node = static_cast<QSGSimpleTextureNode*>(oldNode);
    if (!m_frame || window() == nullptr || width() <= 0.0 || height() <= 0.0) {
        forgetRaster();
        delete node;
        return nullptr;
    }
    const auto nodeNeedsTexture = node == nullptr || node->texture() == nullptr;
    if (node == nullptr) {
        node = new QSGSimpleTextureNode();
        node->setOwnsTexture(true);
    }

    const auto devicePixelRatio = window()->effectiveDevicePixelRatio();
    const auto scale = viewportScale();
    TerminalRasterizer::Options options;
    options.palette = m_palette;
    options.overlay.preedit = m_preedit;
    options.overlay.column = m_frame->cursor.column;
    options.overlay.row = m_frame->cursor.row;
    options.lineHeight = m_settings.lineHeight;
    options.cursorPhaseVisible = m_cursorPhaseVisible;
    const auto sameRaster = m_renderedFrame && !m_renderedImage.isNull()
        && qFuzzyCompare(m_renderedDevicePixelRatio, devicePixelRatio)
        && m_renderedFont == m_font;
    if (nodeNeedsTexture || !sameRaster || m_renderedFrame != m_frame
        || m_renderedOptions != options
        || !qFuzzyCompare(m_renderedViewportScale, scale)) {
        ScopedPerformanceSpan span(u"frame.raster"_s, 16);
        const auto painted = sameRaster
            ? TerminalRasterizer::repaintChangedRows(
                  m_renderedImage,
                  *m_renderedFrame,
                  m_renderedOptions,
                  *m_frame,
                  m_font,
                  options)
            : std::nullopt;
        if (!painted) {
            m_renderedImage = TerminalRasterizer::render(
                *m_frame,
                m_font,
                devicePixelRatio,
                options);
        }
        auto image = m_renderedImage;
        if (!image.isNull() && scale < 1.0) {
            image = image.scaled(
                QSize(std::max(1, qRound(image.width() * scale)),
                    std::max(1, qRound(image.height() * scale))),
                Qt::IgnoreAspectRatio,
                Qt::SmoothTransformation);
        }
        if (image.isNull()) {
            span.setOutcome(u"invalid"_s);
            forgetRaster();
            delete node;
            return nullptr;
        }
        auto* texture = window()->createTextureFromImage(
            image,
            m_frame->background.alpha() == 255 ? QQuickWindow::TextureIsOpaque
                                               : QQuickWindow::TextureHasAlphaChannel);
        if (texture == nullptr) {
            span.setOutcome(u"texture-failed"_s);
            forgetRaster();
            delete node;
            return nullptr;
        }
        node->setTexture(texture);
        m_renderedFrame = m_frame;
        m_renderedOptions = options;
        m_renderedDevicePixelRatio = devicePixelRatio;
        m_renderedViewportScale = scale;
        m_renderedFont = m_font;
    }
    const auto logicalSize = gridSize() * scale;
    node->setRect(QRectF(QPointF {}, logicalSize));
    node->setFiltering(scale == 1.0 ? QSGTexture::Nearest : QSGTexture::Linear);
    return node;
}

void TerminalView::forgetRaster()
{
    m_renderedFrame.reset();
    m_renderedImage = {};
}

}
