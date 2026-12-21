#include "presentation/SessionTilingLayoutModel.hpp"

#include <QtNumeric>

#include <algorithm>
#include <cmath>
#include <limits>
#include <numeric>
#include <ranges>
#include <utility>

namespace kodosi {
namespace {

constexpr qreal minimumTileWidth = 280;
constexpr qreal baseMinimumTileHeight = 170;
constexpr qreal accessibilityMinimumTileHeight = 240;
constexpr qreal accessibilityTextScaleThreshold = 1.3;
constexpr qreal dividerSize = 6;
constexpr qreal targetAspect = 1.3;
constexpr qreal stageInset = 4;
constexpr qreal singleColumnBreakpoint = 620;
constexpr qreal tileSides = 5 + 5;
constexpr qreal tileHeaderAndEdges = 36 + 3 + 5;

qreal layoutPenalty(
    const int columns,
    const int sessionCount,
    const qreal width,
    const qreal height,
    const qreal minimumTileHeight)
{
    const auto rows = (sessionCount + columns - 1) / columns;
    const auto cellWidth =
        (width - std::max(0, columns - 1) * dividerSize) / columns;
    const auto cellHeight =
        (height - std::max(0, rows - 1) * dividerSize) / rows;
    const auto aspectPenalty = std::abs(
        std::log(std::max(0.01, cellWidth / cellHeight) / targetAspect));
    const auto widthPenalty =
        std::max(0.0, minimumTileWidth - cellWidth)
        / minimumTileWidth;
    const auto heightPenalty =
        std::max(0.0, minimumTileHeight - cellHeight)
        / minimumTileHeight;
    const auto emptySlots = rows * columns - sessionCount;
    const auto incompleteRowPenalty =
        static_cast<qreal>(emptySlots) / columns * 0.35;
    return aspectPenalty + widthPenalty * 1.5
        + heightPenalty * 1.5 + incompleteRowPenalty;
}

bool validExtent(const qreal value)
{
    return std::isfinite(value) && value >= 0;
}

}

SessionTilingLayoutModel::SessionTilingLayoutModel(QObject* parent)
    : QAbstractListModel(parent)
{
}

int SessionTilingLayoutModel::rowCount(const QModelIndex& parent) const
{
    return parent.isValid() ? 0 : m_entries.size();
}

QVariant SessionTilingLayoutModel::data(
    const QModelIndex& index,
    const int role) const
{
    if (!index.isValid() || index.row() < 0
        || index.row() >= m_entries.size()) {
        return {};
    }
    const auto& entry = m_entries.at(index.row());
    switch (role) {
    case EntryTypeRole:
        return QVariant::fromValue(entry.type);
    case StableIdRole:
        return entry.stableId;
    case SessionIdRole:
        return entry.sessionId;
    case XRole:
        return entry.x;
    case YRole:
        return entry.y;
    case WidthRole:
        return entry.width;
    case HeightRole:
        return entry.height;
    case VisibleRole:
        return entry.visible;
    case OrientationRole:
        return QVariant::fromValue(entry.orientation);
    case PercentageRole:
        return entry.percentage;
    default:
        return {};
    }
}

QHash<int, QByteArray> SessionTilingLayoutModel::roleNames() const
{
    return {
        {EntryTypeRole, QByteArrayLiteral("entryType")},
        {StableIdRole, QByteArrayLiteral("stableId")},
        {SessionIdRole, QByteArrayLiteral("sessionId")},
        {XRole, QByteArrayLiteral("layoutX")},
        {YRole, QByteArrayLiteral("layoutY")},
        {WidthRole, QByteArrayLiteral("layoutWidth")},
        {HeightRole, QByteArrayLiteral("layoutHeight")},
        {VisibleRole, QByteArrayLiteral("entryVisible")},
        {OrientationRole, QByteArrayLiteral("orientation")},
        {PercentageRole, QByteArrayLiteral("percentage")},
    };
}

qreal SessionTilingLayoutModel::viewportWidth() const noexcept
{
    return m_viewportWidth;
}

qreal SessionTilingLayoutModel::viewportHeight() const noexcept
{
    return m_viewportHeight;
}

qreal SessionTilingLayoutModel::contentHeight() const noexcept
{
    return m_contentHeight;
}

qreal SessionTilingLayoutModel::accessibilityTextScale() const noexcept
{
    return m_accessibilityTextScale;
}

qreal SessionTilingLayoutModel::minimumTileHeight() const noexcept
{
    return m_accessibilityTextScale >= accessibilityTextScaleThreshold
        ? accessibilityMinimumTileHeight
        : baseMinimumTileHeight;
}

void SessionTilingLayoutModel::setViewportWidth(const qreal width)
{
    if (!validExtent(width) || qFuzzyCompare(m_viewportWidth, width)) {
        return;
    }
    m_viewportWidth = width;
    emit viewportChanged();
    rebuild();
}

void SessionTilingLayoutModel::setViewportHeight(const qreal height)
{
    if (!validExtent(height) || qFuzzyCompare(m_viewportHeight, height)) {
        return;
    }
    m_viewportHeight = height;
    emit viewportChanged();
    rebuild();
}

void SessionTilingLayoutModel::setStage(QStringList ids, QString selected, DesktopStateModel::StageLayoutMode mode)
{
    ids.removeDuplicates();
    ids.removeAll(QString {});
    const bool sessionsChanged = ids != m_stagedSessionIds;
    if (sessionsChanged) {
        m_stagedSessionIds = std::move(ids);
        m_lastGridTileGeometry.removeIf([this](const auto& entry) {
            return !m_stagedSessionIds.contains(entry.key());
        });
    }
    const bool selectionChanged = std::exchange(m_selectedSessionId, selected) != selected;
    const bool modeChanged = std::exchange(m_layoutMode, mode) != mode;
    if (sessionsChanged || modeChanged || (selectionChanged && mode == DesktopStateModel::Focus))
        rebuild(sessionsChanged);
}

QSizeF SessionTilingLayoutModel::nextTerminalSize() const
{
    // A new grid starts with even spans, including any shorter last row.
    if (m_layoutMode == DesktopStateModel::Focus)
        return { m_grid.width - tileSides, m_grid.height - tileHeaderAndEdges };
    const auto next = gridFor(m_grid.count + 1);
    const auto row = next.rows - 1;
    return { next.columnSpace(row) / next.cells(row) - tileSides, next.rowSpace / next.rows - tileHeaderAndEdges };
}

QString SessionTilingLayoutModel::neighbor(const QString& sessionId, const QString& direction) const
{
    const auto from = std::ranges::find(m_entries, sessionId, &Entry::sessionId);
    if (sessionId.isEmpty() || from == m_entries.end()) {
        return {};
    }
    const auto left = direction == QStringLiteral("left");
    const auto right = direction == QStringLiteral("right");
    const auto up = direction == QStringLiteral("up");
    QString nearest;
    auto best = std::pair(std::numeric_limits<qreal>::max(), std::numeric_limits<qreal>::max());
    for (const auto& tile : m_entries) {
        if (tile.type != EntryType::Tile || !tile.visible || tile.sessionId == sessionId) {
            continue;
        }
        const auto ahead = left ? from->x - tile.x - tile.width
            : right             ? tile.x - from->x - from->width
            : up                ? from->y - tile.y - tile.height
                                : tile.y - from->y - from->height;
        const auto offset = left || right ? std::abs(tile.y + tile.height / 2 - from->y - from->height / 2)
                                          : std::abs(tile.x + tile.width / 2 - from->x - from->width / 2);
        if (ahead >= 0 && std::pair(ahead, offset) < best) {
            best = {ahead, offset};
            nearest = tile.sessionId;
        }
    }
    return nearest;
}

void SessionTilingLayoutModel::setAccessibilityTextScale(const qreal scale)
{
    if (!std::isfinite(scale)) {
        return;
    }
    const auto clamped = std::clamp(scale, 1.0, 2.0);
    if (qFuzzyCompare(m_accessibilityTextScale, clamped)) {
        return;
    }
    m_accessibilityTextScale = clamped;
    emit accessibilityTextScaleChanged();
    rebuild();
}

int SessionTilingLayoutModel::Grid::cells(int row) const
{
    return std::min(columns, count - row * columns);
}

qreal SessionTilingLayoutModel::Grid::columnSpace(int row) const
{
    return std::max(0.0, width - (cells(row) - 1) * dividerSize);
}

SessionTilingLayoutModel::Grid SessionTilingLayoutModel::gridFor(int count) const
{
    Grid grid;
    grid.count = count;
    grid.width = std::max(0.0, m_viewportWidth - stageInset * 2);
    grid.height = std::max(0.0, m_viewportHeight - stageInset * 2);
    if (count > 0) {
        grid.columns = adaptiveColumnCount(count, grid.width, grid.height);
        grid.rows = (count + grid.columns - 1) / grid.columns;
        grid.rowSpace = std::max(grid.rows * minimumTileHeight(), grid.height - (grid.rows - 1) * dividerSize);
    }
    return grid;
}

qreal SessionTilingLayoutModel::adjustDivider(const QString& stableId, qreal deltaPixels)
{
    if (!std::isfinite(deltaPixels) || qFuzzyIsNull(deltaPixels))
        return 0;
    const auto found = std::ranges::find(m_entries, stableId, &Entry::stableId);
    if (found == m_entries.end() || found->type != EntryType::Divider || !found->visible)
        return 0;

    const bool horizontal = found->orientation == Qt::Horizontal;
    const auto row = found->boundaryRow;
    const auto boundary = horizontal ? row : found->boundaryColumn;
    if (row < 0 || row >= m_grid.rows)
        return 0;
    auto& spans = horizontal ? m_rowProportions : m_columnProportions[row];
    if (boundary <= 0 || boundary >= spans.size())
        return 0;
    const auto total = horizontal ? m_grid.rowSpace : m_grid.columnSpace(row);
    if (total <= 0)
        return 0;
    const auto previous = spans.at(boundary - 1);
    const auto pair = previous + spans.at(boundary);
    const auto minimum = std::min(pair / 2, (horizontal ? minimumTileHeight() : minimumTileWidth) / total);
    const auto next = std::clamp(previous + deltaPixels / total, minimum, pair - minimum);
    spans[boundary - 1] = next;
    spans[boundary] = pair - next;
    rebuild();
    return (next - previous) * total;
}

namespace {

// On resize share the excess across all spans still above the minimum.
void fit(QVector<qreal>& spans, int count, qreal available, qreal minimum, bool reset)
{
    const auto even = 1.0 / count;
    if (reset) {
        spans.fill(even, count);
        return;
    }
    const auto floor = available > 0 ? std::min(minimum / available, even) : 0;
    const auto sum = std::accumulate(spans.cbegin(), spans.cend(), 0.0);
    qreal capacity = 0;
    qreal used = 0;
    for (auto& span : spans) {
        span = std::max(floor, span / sum);
        capacity += span - floor;
        used += span;
    }
    if (used > 1 && capacity > 0) {
        for (auto& span : spans)
            span -= (used - 1) * ((span - floor) / capacity);
    }
}

}

void SessionTilingLayoutModel::rebuild(bool sessionsChanged)
{
    const auto columns = m_grid.columns;
    m_grid = gridFor(static_cast<int>(m_stagedSessionIds.size()));
    const auto reset = sessionsChanged || columns != m_grid.columns;
    m_columnProportions.resize(m_grid.rows);
    if (m_grid.rows == 0) {
        m_rowProportions.clear();
    } else {
        fit(m_rowProportions, m_grid.rows, m_grid.rowSpace, minimumTileHeight(), reset);
        for (int row = 0; row < m_grid.rows; ++row)
            fit(m_columnProportions[row], m_grid.cells(row), m_grid.columnSpace(row), minimumTileWidth, reset);
    }
    const auto height = m_layoutMode == DesktopStateModel::Focus || !m_grid.rows
        ? m_viewportHeight
        : m_grid.rowSpace + (m_grid.rows - 1) * dividerSize + stageInset * 2;
    const bool changed = std::exchange(m_contentHeight, height) != height;
    synchronizeEntries(buildEntries());
    if (changed)
        emit geometryChanged();
}

QVector<SessionTilingLayoutModel::Entry> SessionTilingLayoutModel::buildEntries()
{
    const bool focus = m_layoutMode == DesktopStateModel::Focus;
    QVector<Entry> tiles, rowDividers, columnDividers;
    qreal y = stageInset;
    for (int row = 0; row < m_grid.rows; ++row) {
        const auto rowHeight = m_grid.rowSpace * m_rowProportions.at(row);
        const auto& spans = m_columnProportions.at(row);
        qreal x = stageInset;
        for (int column = 0; column < spans.size(); ++column) {
            const auto& id = m_stagedSessionIds.at(row * m_grid.columns + column);
            const auto width = m_grid.columnSpace(row) * spans.at(column);
            QRectF rect(x, y, width, rowHeight);
            if (!focus)
                m_lastGridTileGeometry.insert(id, rect);
            else if (id == m_selectedSessionId)
                rect = QRectF(stageInset, stageInset, m_grid.width, m_grid.height);
            else
                rect = m_lastGridTileGeometry.value(id, rect);

            tiles.append({
                .type = EntryType::Tile,
                .stableId = QStringLiteral("tile:") + id,
                .sessionId = id,
                .x = rect.x(), .y = rect.y(), .width = rect.width(), .height = rect.height(),
                .visible = !focus || id == m_selectedSessionId,
            });
            x += width;
            if (column + 1 < spans.size()) {
                columnDividers.append({
                    .type = EntryType::Divider,
                    .stableId = QStringLiteral("row.%1.column.%2").arg(row).arg(column + 1),
                    .sessionId = {},
                    .x = x, .y = y, .width = dividerSize, .height = rowHeight,
                    .percentage = spans.at(column) * 100,
                    .orientation = Qt::Vertical,
                    .boundaryRow = row,
                    .boundaryColumn = column + 1,
                    .visible = !focus,
                });
                x += dividerSize;
            }
        }
        y += rowHeight;
        if (row + 1 < m_grid.rows) {
            rowDividers.append({
                .type = EntryType::Divider,
                .stableId = QStringLiteral("row.%1").arg(row + 1),
                .sessionId = {},
                .x = stageInset, .y = y, .width = m_grid.width, .height = dividerSize,
                .percentage = m_rowProportions.at(row) * 100,
                .orientation = Qt::Horizontal,
                .boundaryRow = row + 1,
                .visible = !focus,
            });
            y += dividerSize;
        }
    }
    // Keep tile delegates before dividers for stacking and keyboard traversal.
    tiles.append(std::move(rowDividers));
    tiles.append(std::move(columnDividers));
    return tiles;
}

int SessionTilingLayoutModel::adaptiveColumnCount(
    const int sessionCount,
    const qreal width,
    const qreal height) const
{
    if (sessionCount <= 1 || width <= 0 || height <= 0) {
        return std::max(1, sessionCount);
    }
    if (width < singleColumnBreakpoint) {
        return 1;
    }
    const auto columnsThatFit = std::max(
        1,
        static_cast<int>(
            (width + dividerSize)
            / (minimumTileWidth + dividerSize)));
    const auto maximumColumns =
        std::min(sessionCount, columnsThatFit);
    auto bestColumns = 1;
    auto bestPenalty = std::numeric_limits<qreal>::infinity();
    for (auto columns = 1; columns <= maximumColumns; ++columns) {
        const auto penalty = layoutPenalty(
            columns,
            sessionCount,
            width,
            height,
            minimumTileHeight());
        if (penalty < bestPenalty) {
            bestPenalty = penalty;
            bestColumns = columns;
        }
    }
    return bestColumns;
}

void SessionTilingLayoutModel::synchronizeEntries(const QVector<Entry>& entries)
{
    // Tiles and dividers have distinct stable keys. Moving a row keeps the live terminal attached.
    for (int row = static_cast<int>(m_entries.size()) - 1; row >= 0; --row) {
        if (std::ranges::find(entries, m_entries.at(row).stableId, &Entry::stableId) == entries.end()) {
            beginRemoveRows({}, row, row);
            m_entries.removeAt(row);
            endRemoveRows();
        }
    }
    for (int target = 0; target < entries.size(); ++target) {
        const auto& desired = entries.at(target);
        auto source = target;
        while (source < m_entries.size() && m_entries.at(source).stableId != desired.stableId)
            ++source;
        if (source == m_entries.size()) {
            beginInsertRows({}, target, target);
            m_entries.insert(target, desired);
            endInsertRows();
            continue;
        }
        if (source != target) {
            beginMoveRows({}, source, source, {}, target);
            m_entries.move(source, target);
            endMoveRows();
        }
        if (m_entries.at(target) != desired) {
            m_entries[target] = desired;
            emit dataChanged(index(target), index(target));
        }
    }
}

}
