#include "presentation/SessionTilingLayoutModel.hpp"

#include <QFontMetricsF>
#include <QGuiApplication>

#include <algorithm>
#include <cmath>
#include <limits>
#include <numeric>
#include <utility>

using namespace Qt::StringLiterals;

namespace kodosi {
namespace {

constexpr qreal minimumWidth = 280;
constexpr qreal dividerSize = 6;
constexpr qreal targetAspect = 1.3;
constexpr qreal stageInset = 4;
constexpr qreal singleColumnBreakpoint = 620;
constexpr qreal tileSides = 5 + 5;
constexpr qreal tileHeaderAndEdges = 36 + 3 + 5;

qreal minimumHeight()
{
    const bool largeText = QFontMetricsF(QGuiApplication::font()).height() >= 16 * 1.3;
    return largeText ? 240 : 170;
}

/// How far a grid with this many columns is from tiles that are large enough and shaped like a terminal.
qreal penalty(int columns, int count, qreal width, qreal height)
{
    const auto rows = (count + columns - 1) / columns;
    const auto cellWidth = (width - (columns - 1) * dividerSize) / columns;
    const auto cellHeight = (height - (rows - 1) * dividerSize) / rows;
    const auto shape = std::abs(std::log(std::max(0.01, cellWidth / cellHeight) / targetAspect));
    const auto tooNarrow = std::max(0.0, minimumWidth - cellWidth) / minimumWidth;
    const auto tooLow = std::max(0.0, minimumHeight() - cellHeight) / minimumHeight();
    const auto empty = qreal(rows * columns - count) / columns;
    return shape + tooNarrow * 1.5 + tooLow * 1.5 + empty * 0.35;
}

int columnsFor(int count, qreal width, qreal height)
{
    if (count <= 1 || width < singleColumnBreakpoint || height <= 0)
        return 1;
    const auto most = std::clamp(int((width + dividerSize) / (minimumWidth + dividerSize)), 1, count);
    auto best = 1;
    for (int columns = 2; columns <= most; ++columns) {
        if (penalty(columns, count, width, height) < penalty(best, count, width, height))
            best = columns;
    }
    return best;
}

/// Shares the space out again after a new size. The parts that are above the least give what the others lack.
void fit(QList<qreal>& parts, int count, qreal space, qreal minimum, bool even)
{
    if (even) {
        parts.fill(1.0 / count, count);
        return;
    }
    const auto least = space > 0 ? std::min(minimum / space, 1.0 / count) : 0;
    const auto sum = std::accumulate(parts.cbegin(), parts.cend(), 0.0);
    qreal spare = 0;
    qreal used = 0;
    for (auto& part : parts) {
        part = std::max(least, part / sum);
        spare += part - least;
        used += part;
    }
    if (used > 1 && spare > 0) {
        for (auto& part : parts)
            part -= (used - 1) * ((part - least) / spare);
    }
}

QVariantMap entry(const QString& id, const QString& sessionId, const QRectF& place, bool shown)
{
    return { { u"id"_s, id }, { u"sessionId"_s, sessionId }, { u"place"_s, place }, { u"shown"_s, shown } };
}

QVariantMap divider(int row, int column, const QRectF& place, qreal part, bool shown)
{
    auto divider = entry(u"divider.%1.%2"_s.arg(row).arg(column), {}, place, shown);
    divider.insert(u"row"_s, row);
    divider.insert(u"column"_s, column);
    divider.insert(u"percentage"_s, part * 100);
    return divider;
}

}

int SessionTilingLayoutModel::Grid::cells(int row) const
{
    return std::min(columns, count - row * columns);
}

qreal SessionTilingLayoutModel::Grid::columnSpace(int row) const
{
    return std::max(0.0, width - (cells(row) - 1) * dividerSize);
}

SessionTilingLayoutModel::SessionTilingLayoutModel()
{
    connect(this, &SessionTilingLayoutModel::viewportChanged, this, [this] { rebuild(false); });
}

void SessionTilingLayoutModel::setStage(const QStringList& sessionIds, const QString& selected, DesktopStateModel::StageLayoutMode mode)
{
    const bool others = std::exchange(m_sessions, sessionIds) != sessionIds;
    m_selected = selected;
    m_mode = mode;
    m_tiles.removeIf([this](const auto& tile) { return !m_sessions.contains(tile.key()); });
    rebuild(others);
}

QSizeF SessionTilingLayoutModel::nextTerminalSize() const
{
    // A new grid starts with even parts, including any shorter last row.
    if (m_mode == DesktopStateModel::Focus)
        return { m_grid.width - tileSides, m_grid.height - tileHeaderAndEdges };
    const auto next = gridFor(m_grid.count + 1);
    const auto row = next.rows - 1;
    return { next.columnSpace(row) / next.cells(row) - tileSides, next.rowSpace / next.rows - tileHeaderAndEdges };
}

QString SessionTilingLayoutModel::neighbor(const QString& sessionId, const QString& direction) const
{
    const auto from = m_tiles.value(sessionId);
    QString nearest;
    auto best = std::pair(std::numeric_limits<qreal>::max(), std::numeric_limits<qreal>::max());
    if (m_mode == DesktopStateModel::Focus || from.isNull())
        return {};
    for (const auto& [id, tile] : m_tiles.asKeyValueRange()) {
        const bool level = direction == "left"_L1 || direction == "right"_L1;
        const auto ahead = direction == "left"_L1 ? from.left() - tile.right()
            : direction == "right"_L1             ? tile.left() - from.right()
            : direction == "up"_L1                ? from.top() - tile.bottom()
                                                  : tile.top() - from.bottom();
        const auto off = tile.center() - from.center();
        if (const auto far = std::pair(ahead, std::abs(level ? off.y() : off.x())); ahead >= 0 && far < best) {
            best = far;
            nearest = id;
        }
    }
    return nearest;
}

SessionTilingLayoutModel::Grid SessionTilingLayoutModel::gridFor(int count) const
{
    Grid grid { .count = count, .width = std::max(0.0, m_viewport.width() - stageInset * 2),
        .height = std::max(0.0, m_viewport.height() - stageInset * 2) };
    if (count > 0) {
        grid.columns = columnsFor(count, grid.width, grid.height);
        grid.rows = (count + grid.columns - 1) / grid.columns;
        grid.rowSpace = std::max(grid.rows * minimumHeight(), grid.height - (grid.rows - 1) * dividerSize);
    }
    return grid;
}

qreal SessionTilingLayoutModel::moveDivider(int row, int column, qreal pixels)
{
    const bool rows = column == 0;
    const auto after = rows ? row : column;
    auto& parts = rows ? m_rows : m_columns[row];
    const auto space = rows ? m_grid.rowSpace : m_grid.columnSpace(row);
    const auto before = parts.at(after - 1);
    const auto both = before + parts.at(after);
    const auto least = std::min(both / 2, (rows ? minimumHeight() : minimumWidth) / space);
    const auto next = std::clamp(before + pixels / space, least, both - least);
    parts[after - 1] = next;
    parts[after] = both - next;
    rebuild(false);
    return (next - before) * space;
}

void SessionTilingLayoutModel::rebuild(bool even)
{
    const bool focus = m_mode == DesktopStateModel::Focus;
    const auto columns = m_grid.columns;
    m_grid = gridFor(int(m_sessions.size()));
    even = even || columns != m_grid.columns;
    m_columns.resize(m_grid.rows);
    if (m_grid.rows > 0)
        fit(m_rows, m_grid.rows, m_grid.rowSpace, minimumHeight(), even);

    QVariantList tiles, rowDividers, columnDividers;
    qreal y = stageInset;
    for (int row = 0; row < m_grid.rows; ++row) {
        auto& parts = m_columns[row];
        fit(parts, m_grid.cells(row), m_grid.columnSpace(row), minimumWidth, even);
        const auto height = m_grid.rowSpace * m_rows.at(row);
        qreal x = stageInset;
        for (int column = 0; column < parts.size(); ++column) {
            const auto& id = m_sessions.at(row * m_grid.columns + column);
            const QRectF place(x, y, m_grid.columnSpace(row) * parts.at(column), height);
            if (!focus || !m_tiles.contains(id))
                m_tiles.insert(id, place);
            const bool alone = focus && id == m_selected;
            tiles.append(entry(u"tile:"_s + id, id,
                alone ? QRectF(stageInset, stageInset, m_grid.width, m_grid.height) : m_tiles.value(id), alone || !focus));
            x = place.right() + dividerSize;
            if (column + 1 < parts.size())
                columnDividers.append(divider(row, column + 1, { place.right(), y, dividerSize, height }, parts.at(column), !focus));
        }
        y += height;
        if (row + 1 < m_grid.rows)
            rowDividers.append(divider(row + 1, 0, { stageInset, y, m_grid.width, dividerSize }, m_rows.at(row), !focus));
        y += dividerSize;
    }
    // Tiles come before dividers, in what lies on top and in what Tab reaches.
    setValues(tiles + rowDividers + columnDividers);
    const auto height = focus || m_grid.rows == 0 ? m_viewport.height()
                                                  : m_grid.rowSpace + (m_grid.rows - 1) * dividerSize + stageInset * 2;
    if (std::exchange(m_contentHeight, height) != height)
        emit contentHeightChanged();
}

}
