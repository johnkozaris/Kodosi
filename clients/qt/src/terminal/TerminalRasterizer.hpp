#pragma once

#include "terminal/TerminalFrame.hpp"
#include "terminal/TerminalStyle.hpp"

#include <QFont>
#include <QImage>
#include <QRect>
#include <QSizeF>

#include <optional>

namespace kodosi {

/// Draws what a terminal shows into a picture.
class TerminalRasterizer final {
public:
    struct Palette {
        QColor selectionBackground;
        QColor selectionForeground;
        double minimumContrast = 1;

        bool operator==(const Palette&) const = default;
    };
    /// What a person composes at the cursor.
    struct Overlay {
        QString preedit;
        std::uint16_t column = 0;
        std::uint16_t row = 0;

        bool operator==(const Overlay&) const = default;
    };
    struct Options {
        Palette palette = TerminalRasterizer::palette(TerminalLook::Dark);
        Overlay overlay;
        qreal lineHeight = 1;
        bool cursorPhaseVisible = true;

        bool operator==(const Options&) const = default;
    };

    [[nodiscard]] static Palette palette(TerminalLook look);
    [[nodiscard]] static QSizeF cellSize(const QFont& font, qreal lineHeight, qreal devicePixelRatio);
    [[nodiscard]] static QSizeF logicalSize(const TerminalFrame& frame, const QFont& font, qreal lineHeight, qreal devicePixelRatio);
    /// Empty when the picture would be larger than a graphics card takes.
    [[nodiscard]] static QImage render(const TerminalFrame& frame, const QFont& font, qreal devicePixelRatio, const Options& options);
    /// Brings the picture of an earlier frame up to date and answers with the part that changed. Nothing when only a
    /// new picture helps.
    [[nodiscard]] static std::optional<QRect> repaintChangedRows(QImage& image, const TerminalFrame& earlier,
        const Options& earlierOptions, const TerminalFrame& frame, const QFont& font, const Options& options);
};

}
