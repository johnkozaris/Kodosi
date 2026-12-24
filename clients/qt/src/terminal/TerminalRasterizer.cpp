#include "terminal/TerminalRasterizer.hpp"

#include <QFontMetricsF>
#include <QGlyphRun>
#include <QPainter>
#include <QPainterPath>
#include <QRawFont>

#include <algorithm>
#include <array>
#include <cmath>
#include <cstring>
#include <utility>
#include <vector>

namespace kodosi {
namespace {

using Options = TerminalRasterizer::Options;
using Layer = TerminalImagePlacement::Layer;

constexpr int mostTextureSide = 16'384;
constexpr qint64 mostImageBytes = 256LL * 1024 * 1024;
constexpr QStringView kittyPlaceholder = u"\U0010EEEE";
constexpr int minimumScrollGain = 2;

struct Metrics {
    qreal width;
    qreal height;
    qreal ascent;

    Metrics(const QFont& font, qreal lineHeight, qreal ratio)
    {
        const auto devicePixels = [ratio](qreal value) { return std::ceil(value * ratio) / ratio; };
        const QFontMetricsF metrics(font);
        const auto plain = devicePixels(metrics.height());
        width = devicePixels(metrics.horizontalAdvance(u'M'));
        height = devicePixels(plain * lineHeight);
        ascent = std::round((metrics.ascent() + (height - plain) / 2) * ratio) / ratio;
    }

    [[nodiscard]] QRectF bounds(int column, int row, int columns = 1, int rows = 1) const
    {
        return { width * column, height * row, width * columns, height * rows };
    }
};

void fillBlock(QPainter& painter, const QRectF& bounds, QColor color, const QRectF& part, qreal opacity = 1)
{
    color.setAlphaF(color.alphaF() * opacity);
    const auto ratio = painter.device()->devicePixelRatio();
    const auto edge = [ratio](qreal origin, qreal size, qreal fraction) {
        return (std::round(origin * ratio) + std::round(std::round(size * ratio) * fraction)) / ratio;
    };
    const auto corner = [&](const QPointF& at) {
        return QPointF(edge(bounds.left(), bounds.width(), at.x()), edge(bounds.top(), bounds.height(), at.y()));
    };
    painter.fillRect(QRectF(corner(part.topLeft()), corner(part.bottomRight())), color);
}

/// The blocks U+2580 to U+259F.
void drawBlockElement(QPainter& painter, const QRectF& bounds, char16_t character, const QColor& color)
{
    static constexpr std::array<std::uint8_t, 10> quadrants { 4, 8, 1, 13, 9, 7, 11, 2, 6, 14 };
    const auto eighths = (character - 0x2580) / 8.0;
    if (character == 0x2580)
        fillBlock(painter, bounds, color, { 0, 0, 1, 0.5 });
    else if (character <= 0x2588)
        fillBlock(painter, bounds, color, { 0, 1 - eighths, 1, eighths });
    else if (character <= 0x258F)
        fillBlock(painter, bounds, color, { 0, 0, 2 - eighths, 1 });
    else if (character == 0x2590)
        fillBlock(painter, bounds, color, { 0.5, 0, 0.5, 1 });
    else if (character <= 0x2593)
        fillBlock(painter, bounds, color, { 0, 0, 1, 1 }, (character - 0x2590) / 4.0);
    else if (character == 0x2594)
        fillBlock(painter, bounds, color, { 0, 0, 1, 0.125 });
    else if (character == 0x2595)
        fillBlock(painter, bounds, color, { 0.875, 0, 0.125, 1 });
    for (int quadrant = 0; character >= 0x2596 && quadrant < 4; ++quadrant) {
        if (quadrants[static_cast<std::size_t>(character - 0x2596)] & (1 << quadrant))
            fillBlock(painter, bounds, color, { quadrant % 2 * 0.5, quadrant / 2 * 0.5, 0.5, 0.5 });
    }
}

/// The marks U+E0B0 to U+E0BF that a prompt puts between its parts, as a face or as a line.
void drawSeparator(QPainter& painter, const QRectF& bounds, char16_t character, const QColor& color)
{
    const auto topLeft = bounds.topLeft(), topRight = bounds.topRight();
    const auto bottomLeft = bounds.bottomLeft(), bottomRight = bounds.bottomRight();
    const QPointF left(bounds.left(), bounds.center().y()), right(bounds.right(), bounds.center().y());
    const bool line = character % 2 == 1;
    QPainterPath path;
    const auto through = [&](std::initializer_list<QPointF> points) {
        path.addPolygon(QPolygonF(points));
        if (!line)
            path.closeSubpath();
    };
    const auto bulge = [&](qreal start, qreal sweep) {
        const QRectF circle(start, bounds.top(), bounds.width() * 2, bounds.height());
        path.arcMoveTo(circle, 90);
        path.arcTo(circle, 90, sweep);
    };
    switch (character) {
    case 0xE0B0:
    case 0xE0B1:
        through({ topLeft, right, bottomLeft });
        break;
    case 0xE0B2:
    case 0xE0B3:
        through({ topRight, left, bottomRight });
        break;
    case 0xE0B4:
    case 0xE0B5:
        bulge(bounds.left() - bounds.width(), -180);
        break;
    case 0xE0B6:
    case 0xE0B7:
        bulge(bounds.left(), 180);
        break;
    case 0xE0B8:
        through({ topLeft, bottomRight, bottomLeft });
        break;
    case 0xE0BA:
        through({ topRight, bottomRight, bottomLeft });
        break;
    case 0xE0BC:
        through({ topLeft, topRight, bottomLeft });
        break;
    case 0xE0BE:
        through({ topLeft, topRight, bottomRight });
        break;
    case 0xE0B9:
    case 0xE0BF:
        through({ topLeft, bottomRight });
        break;
    default:
        through({ bottomLeft, topRight });
        break;
    }
    painter.save();
    painter.setRenderHint(QPainter::Antialiasing);
    painter.setPen(line ? QPen(color, std::max(1.0, bounds.height() / 16), Qt::SolidLine, Qt::FlatCap, Qt::MiterJoin) : QPen(Qt::NoPen));
    painter.setBrush(line ? QBrush(Qt::NoBrush) : QBrush(color));
    painter.drawPath(path);
    painter.restore();
}

double luminance(const QColor& color)
{
    static const auto linear = [] {
        std::array<double, 256> channels {};
        for (std::size_t index = 0; index < channels.size(); ++index) {
            const auto encoded = static_cast<double>(index) / 255;
            channels[index] = encoded <= 0.04045 ? encoded / 12.92 : std::pow((encoded + 0.055) / 1.055, 2.4);
        }
        return channels;
    }();
    const auto channel = [](int value) { return linear[static_cast<std::size_t>(value)]; };
    return 0.2126 * channel(color.red()) + 0.7152 * channel(color.green()) + 0.0722 * channel(color.blue());
}

double contrast(double first, double second)
{
    return (std::max(first, second) + 0.05) / (std::min(first, second) + 0.05);
}

/// Lines, blocks and prompt marks keep their colour, because they join their neighbours.
bool isGraphics(const QString& grapheme)
{
    const auto first = grapheme.front();
    const auto character = first.isHighSurrogate() && grapheme.size() > 1 ? QChar::surrogateToUcs4(first, grapheme.at(1))
                                                                          : static_cast<char32_t>(first.unicode());
    return (character >= 0x2500 && character <= 0x259F) || (character >= 0xE0B0 && character <= 0xE0D7)
        || (character >= 0x1FB00 && character <= 0x1FBFF) || (character >= 0x1CC00 && character <= 0x1CEBF);
}

QColor legibleForeground(const TerminalCell& cell, double minimumContrast)
{
    const auto background = luminance(cell.background);
    if (isGraphics(cell.grapheme) || contrast(luminance(cell.foreground), background) >= minimumContrast)
        return cell.foreground;
    QColor legible(contrast(1, background) > contrast(0, background) ? Qt::white : Qt::black);
    legible.setAlpha(cell.foreground.alpha());
    return legible;
}

bool cursorShows(const TerminalFrame& frame, const Options& options)
{
    return frame.cursor.visible && options.cursorPhaseVisible && frame.cursor.column < frame.columns && frame.cursor.row < frame.rows;
}

/// Draws rows of a frame into its picture.
class RowPainter {
public:
    RowPainter(QImage& image, const TerminalFrame& frame, const QFont& font, const Metrics& cell, const Options& options)
        : m_frame(frame)
        , m_cell(cell)
        , m_options(options)
        , m_painter(&image)
    {
        for (std::size_t face = 0; face < m_faces.size(); ++face) {
            m_faces[face].font = font;
            m_faces[face].font.setBold(face & 1);
            m_faces[face].font.setItalic(face & 2);
        }
        m_painter.setRenderHints(QPainter::TextAntialiasing | QPainter::SmoothPixmapTransform);
    }

    /// Paints over what was in these rows.
    void repaint(int first, int last)
    {
        const auto bounds = m_cell.bounds(0, first, m_frame.columns, last - first + 1);
        m_painter.setClipRect(bounds);
        m_painter.fillRect(bounds, m_frame.background);
        paint(first, last);
    }

    void paint(int first, int last)
    {
        images(Layer::BelowBackground);
        for (int row = first; row <= last; ++row)
            backgrounds(row);
        images(Layer::BelowText);
        // A glyph can reach into the row above or below its own.
        for (int row = std::max(0, first - 1); row <= std::min(last + 1, m_frame.rows - 1); ++row)
            text(row);
        images(Layer::AboveText);
        preedit();
        cursor();
    }

private:
    struct Face {
        QFont font;
        QRawFont glyphs;
    };
    /// Letters of one row that look alike. The font draws them in one go.
    struct Letters {
        Face* face = nullptr;
        QColor color;
        QString characters;
        QList<QPointF> places;
    };

    const TerminalFrame& m_frame;
    const Metrics& m_cell;
    const Options& m_options;
    std::array<Face, 4> m_faces;
    QPainter m_painter;

    [[nodiscard]] const TerminalCell& cell(int column, int row) const
    {
        return m_frame.lines[static_cast<std::size_t>(row)]->cells[static_cast<std::size_t>(column)];
    }

    void images(Layer layer)
    {
        for (const auto& image : m_frame.images) {
            const auto& at = image.bounds;
            if (image.layer == layer)
                m_painter.drawImage(QRectF(at.x() * m_cell.width, at.y() * m_cell.height, at.width() * m_cell.width, at.height() * m_cell.height),
                    image.pixels, image.source);
        }
    }

    void backgrounds(int row)
    {
        const auto colorAt = [&](int column) -> const QColor& {
            const auto& shown = cell(column, row);
            return shown.selected ? m_options.palette.selectionBackground : shown.background;
        };
        for (int column = 0, end = 0; column < m_frame.columns; column = end) {
            const auto& color = colorAt(column);
            for (end = column + 1; end < m_frame.columns && colorAt(end) == color;)
                ++end;
            if (color != m_frame.background)
                m_painter.fillRect(m_cell.bounds(column, row, end - column), color);
        }
    }

    void text(int row)
    {
        Letters letters;
        for (int column = 0; column < m_frame.columns; ++column) {
            const auto& shown = cell(column, row);
            if (shown.width == 0 || shown.grapheme.isEmpty() || shown.grapheme.startsWith(kittyPlaceholder))
                continue;
            const auto bounds = m_cell.bounds(column, row, shown.width);
            const auto color = shown.selected ? m_options.palette.selectionForeground : legibleForeground(shown, m_options.palette.minimumContrast);
            const auto character = shown.grapheme.size() == 1 ? shown.grapheme.front().unicode() : char16_t {};
            if (character >= 0x2580 && character <= 0x259F) {
                drawBlockElement(m_painter, bounds, character, color);
            } else if (character >= 0xE0B0 && character <= 0xE0BF) {
                drawSeparator(m_painter, bounds, character, color);
            } else if (character != u' ') {
                auto* face = &m_faces[(shown.bold ? 1U : 0U) | (shown.italic ? 2U : 0U)];
                const QPointF place(bounds.left(), bounds.top() + m_cell.ascent);
                if (character == 0) {
                    draw(*face, color, shown.grapheme, place);
                } else {
                    if (letters.face != face || letters.color != color)
                        draw(std::exchange(letters, { .face = face, .color = color, .characters = {}, .places = {} }));
                    letters.characters += shown.grapheme;
                    letters.places += place;
                }
            }
            const auto line = [&](qreal y) {
                m_painter.setPen(QPen(color, 1));
                m_painter.drawLine(QPointF(bounds.left(), y), QPointF(bounds.right(), y));
            };
            if (shown.underline != 0)
                line(bounds.bottom() - 1);
            if (shown.underline == 2)
                line(bounds.bottom() - 3);
            if (shown.strikethrough)
                line(bounds.center().y());
            if (shown.overline)
                line(bounds.top() + 1);
        }
        draw(std::move(letters));
    }

    void draw(const Face& face, const QColor& color, const QString& grapheme, const QPointF& place)
    {
        m_painter.setFont(face.font);
        m_painter.setPen(color);
        m_painter.drawText(place, grapheme);
    }

    void draw(Letters letters)
    {
        if (letters.characters.isEmpty())
            return;
        auto& [face, color, characters, places] = letters;
        if (!face->glyphs.isValid())
            face->glyphs = QRawFont::fromFont(face->font);
        auto glyphs = face->glyphs.glyphIndexesForString(characters);
        // What the font does not have comes from another one.
        for (auto index = glyphs.size(); index-- > 0;) {
            if (glyphs[index] != 0)
                continue;
            draw(*face, color, characters.sliced(index, 1), places[index]);
            glyphs.removeAt(index);
            places.removeAt(index);
        }
        QGlyphRun run;
        run.setRawFont(face->glyphs);
        run.setGlyphIndexes(glyphs);
        run.setPositions(places);
        m_painter.setPen(color);
        m_painter.drawGlyphRun({}, run);
    }

    void preedit()
    {
        const auto& [words, column, row] = m_options.overlay;
        if (words.isEmpty() || column >= m_frame.columns || row >= m_frame.rows)
            return;
        const auto bounds = m_cell.bounds(column, row, static_cast<int>(words.size()));
        m_painter.fillRect(bounds, m_options.palette.selectionBackground);
        m_painter.setFont(m_faces.front().font);
        m_painter.setPen(m_options.palette.selectionForeground);
        m_painter.drawText(QPointF(bounds.left(), bounds.top() + m_cell.ascent), words);
        m_painter.drawLine(QPointF(bounds.left(), bounds.bottom() - 1), QPointF(bounds.right(), bounds.bottom() - 1));
    }

    void cursor()
    {
        if (!cursorShows(m_frame, m_options))
            return;
        const auto& cursor = m_frame.cursor;
        const int column = cursor.column - (cursor.wideTail && cursor.column > 0 ? 1 : 0);
        const auto bounds = m_cell.bounds(column, cursor.row, std::max<int>(1, cell(column, cursor.row).width));
        auto color = m_frame.cursorColor;
        switch (cursor.style) {
        case TerminalCursorStyle::Bar:
            m_painter.fillRect(QRectF(bounds.left(), bounds.top(), 2, bounds.height()), color);
            break;
        case TerminalCursorStyle::Underline:
            m_painter.fillRect(QRectF(bounds.left(), bounds.bottom() - 2, bounds.width(), 2), color);
            break;
        case TerminalCursorStyle::HollowBlock:
            m_painter.setPen(QPen(color, 1));
            m_painter.drawRect(bounds.adjusted(0.5, 0.5, -0.5, -0.5));
            break;
        case TerminalCursorStyle::Block:
            color.setAlpha(150);
            m_painter.fillRect(bounds, color);
            break;
        }
    }
};

/// By how many rows the lines moved up since the earlier frame, when that keeps more of them than painting in place.
int scrollOf(const TerminalFrame& earlier, const TerminalFrame& frame)
{
    const auto kept = [&](int shift) {
        int count = 0;
        for (int row = std::max(0, -shift); row < std::min<int>(frame.rows, frame.rows - shift); ++row)
            count += frame.lines[static_cast<std::size_t>(row)] == earlier.lines[static_cast<std::size_t>(row + shift)] ? 1 : 0;
        return count;
    };
    std::pair best { kept(0) + minimumScrollGain - 1, 0 };
    for (int shift = 1 - frame.rows; shift < frame.rows; ++shift) {
        if (const auto count = shift == 0 ? 0 : kept(shift); count > best.first)
            best = { count, shift };
    }
    return best.second;
}

void moveRows(QImage& image, int shift, int rowPixels)
{
    const auto offset = qsizetype { std::abs(shift) } * rowPixels * image.bytesPerLine();
    if (shift == 0 || offset >= image.sizeInBytes())
        return;
    auto* bits = image.bits();
    std::memmove(shift > 0 ? bits : bits + offset, shift > 0 ? bits + offset : bits, static_cast<std::size_t>(image.sizeInBytes() - offset));
}

/// The rows of the moved picture that no longer show what the frame has.
std::vector<bool> changedRows(const TerminalFrame& earlier, const Options& earlierOptions, const TerminalFrame& frame,
    const Options& options, int shift)
{
    const int rows = frame.rows;
    std::vector<bool> changed(frame.rows, false);
    const auto mark = [&](int row) {
        if (row >= 0 && row < rows)
            changed[static_cast<std::size_t>(row)] = true;
    };
    const auto markGlyphs = [&](int row) {
        for (const auto reach : { row - 1, row, row + 1 })
            mark(reach);
    };
    for (int row = 0; row < rows; ++row) {
        const auto source = row + shift;
        if (source < 0 || source >= rows || frame.lines[static_cast<std::size_t>(row)] != earlier.lines[static_cast<std::size_t>(source)])
            markGlyphs(row);
    }
    if (shift != 0)
        mark(shift > 0 ? 0 : rows - 1);
    const bool showed = cursorShows(earlier, earlierOptions);
    const bool shows = cursorShows(frame, options);
    if (shift != 0 || showed != shows || earlier.cursor != frame.cursor || earlier.cursorColor != frame.cursorColor) {
        if (showed)
            mark(earlier.cursor.row - shift);
        if (shows)
            mark(frame.cursor.row);
    }
    if (shift != 0 || earlierOptions.overlay != options.overlay) {
        if (!earlierOptions.overlay.preedit.isEmpty())
            markGlyphs(earlierOptions.overlay.row - shift);
        if (!options.overlay.preedit.isEmpty())
            markGlyphs(options.overlay.row);
    }
    auto moved = earlier.images;
    for (auto& image : moved)
        image.bounds.translate(0, -shift);
    if (moved != frame.images) {
        for (const auto* images : { &std::as_const(moved), &frame.images }) {
            for (const auto& image : *images) {
                for (int row = std::max(0, static_cast<int>(std::floor(image.bounds.top()))); row < std::min<qreal>(rows, image.bounds.bottom()); ++row)
                    mark(row);
            }
        }
    }
    return changed;
}

}

TerminalRasterizer::Palette TerminalRasterizer::palette(TerminalLook look)
{
    const auto& colors = terminalColors(look);
    const auto color = [](TerminalRgb rgb) { return QColor(rgb.red, rgb.green, rgb.blue); };
    return { .selectionBackground = color(colors.selectionBackground), .selectionForeground = color(colors.selectionForeground),
        .minimumContrast = colors.minimumContrast };
}

QSizeF TerminalRasterizer::cellSize(const QFont& font, qreal lineHeight, qreal devicePixelRatio)
{
    return Metrics(font, lineHeight, devicePixelRatio).bounds(0, 0).size();
}

QSizeF TerminalRasterizer::logicalSize(const TerminalFrame& frame, const QFont& font, qreal lineHeight, qreal devicePixelRatio)
{
    const auto cell = cellSize(font, lineHeight, devicePixelRatio);
    return { cell.width() * frame.columns, cell.height() * frame.rows };
}

QImage TerminalRasterizer::render(const TerminalFrame& frame, const QFont& font, qreal devicePixelRatio, const Options& options)
{
    const Metrics cell(font, options.lineHeight, devicePixelRatio);
    const auto size = (QSizeF(cell.width * frame.columns, cell.height * frame.rows) * devicePixelRatio).toSize();
    if (size.isEmpty() || size.width() > mostTextureSide || size.height() > mostTextureSide
        || qint64 { size.width() } * size.height() * 4 > mostImageBytes)
        return {};
    QImage image(size, QImage::Format_RGBX8888);
    if (image.isNull())
        return {};
    image.setDevicePixelRatio(devicePixelRatio);
    image.fill(frame.background);
    RowPainter(image, frame, font, cell, options).paint(0, frame.rows - 1);
    return image;
}

std::optional<QRect> TerminalRasterizer::repaintChangedRows(QImage& image, const TerminalFrame& earlier, const Options& earlierOptions,
    const TerminalFrame& frame, const QFont& font, const Options& options)
{
    const auto ratio = image.devicePixelRatio();
    const Metrics cell(font, options.lineHeight, ratio);
    const auto size = (QSizeF(cell.width * frame.columns, cell.height * frame.rows) * ratio).toSize();
    if (size != image.size() || frame.columns != earlier.columns || frame.rows != earlier.rows || frame.background != earlier.background
        || options.palette != earlierOptions.palette || options.lineHeight != earlierOptions.lineHeight)
        return std::nullopt;
    const auto rowPixels = static_cast<int>(std::lround(cell.height * ratio));
    const auto shift = scrollOf(earlier, frame);
    moveRows(image, shift, rowPixels);
    const auto changed = changedRows(earlier, earlierOptions, frame, options, shift);
    QRect repainted;
    if (!std::ranges::contains(changed, true))
        return repainted;
    RowPainter painter(image, frame, font, cell, options);
    for (int row = 0; row < frame.rows; ++row) {
        const int first = row;
        while (row < frame.rows && changed[static_cast<std::size_t>(row)])
            ++row;
        if (row == first)
            continue;
        painter.repaint(first, row - 1);
        repainted |= QRect(0, first * rowPixels, size.width(), (row - first) * rowPixels);
    }
    return shift == 0 ? repainted : image.rect();
}

}
