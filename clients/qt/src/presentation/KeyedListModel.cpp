#include "presentation/KeyedListModel.hpp"

#include <QSet>
#include <QVariantMap>

#include <algorithm>
#include <utility>

using namespace Qt::StringLiterals;

namespace kodosi {

void KeyedListModel::setKey(const QString& key)
{
    if (m_key == key)
        return;
    m_key = key;
    emit keyChanged();
}

QString KeyedListModel::keyOf(const QVariant& value) const
{
    return value.toMap().value(m_key).toString();
}

int KeyedListModel::indexOfKey(const QString& key) const
{
    const auto found = std::ranges::find_if(m_values, [&](const QVariant& value) { return keyOf(value) == key; });
    return found == m_values.cend() ? -1 : static_cast<int>(found - m_values.cbegin());
}

void KeyedListModel::setValues(const QVariantList& next)
{
    // Most of a long list stays as it is.
    const auto same = std::ranges::mismatch(std::as_const(m_values), next).in1 - m_values.cbegin();
    if (same == m_values.size() && same == next.size())
        return;
    if (m_values.isEmpty() || next.isEmpty()) {
        replaceTail(0, next);
        return;
    }
    const auto before = m_values.size();
    QSet<QString> kept;
    kept.reserve(next.size() - same);
    for (auto row = same; row < next.size(); ++row)
        kept.insert(keyOf(next.at(row)));
    if (same == 0 && std::ranges::none_of(m_values, [&](const QVariant& item) { return kept.contains(keyOf(item)); })) {
        beginResetModel();
        m_values = next;
        endResetModel();
        emit valuesChanged();
        if (m_values.size() != before)
            emit countChanged();
        return;
    }
    for (auto end = before; end > same;) {
        auto start = end;
        while (start > same && !kept.contains(keyOf(m_values.at(start - 1))))
            --start;
        if (start < end) {
            beginRemoveRows({}, static_cast<int>(start), static_cast<int>(end - 1));
            m_values.remove(start, end - start);
            endRemoveRows();
        }
        end = start - 1;
    }
    for (auto row = static_cast<int>(same); row < next.size(); ++row) {
        if (row == m_values.size()) {
            beginInsertRows({}, row, static_cast<int>(next.size() - 1));
            m_values.append(next.sliced(row));
            endInsertRows();
            break;
        }
        const auto key = keyOf(next.at(row));
        auto found = row;
        while (found < m_values.size() && keyOf(m_values.at(found)) != key)
            ++found;
        if (found == m_values.size()) {
            beginInsertRows({}, row, row);
            m_values.insert(row, next.at(row));
            endInsertRows();
            continue;
        }
        if (found != row) {
            beginMoveRows({}, static_cast<int>(found), static_cast<int>(found), {}, row);
            m_values.move(found, row);
            endMoveRows();
        }
        if (m_values.at(row) != next.at(row)) {
            m_values[row] = next.at(row);
            emit dataChanged(index(row), index(row));
        }
    }
    if (m_values.size() > next.size()) {
        beginRemoveRows({}, static_cast<int>(next.size()), static_cast<int>(m_values.size() - 1));
        m_values.resize(next.size());
        endRemoveRows();
    }
    emit valuesChanged();
    if (m_values.size() != before)
        emit countChanged();
}

void KeyedListModel::replaceTail(qsizetype first, const QVariantList& tail)
{
    const auto before = m_values.size();
    Q_ASSERT(first >= 0 && first <= before);
    const auto after = first + tail.size();
    const auto shared = std::min(before, after);
    bool changed = false;
    for (auto row = first; row < shared; ++row)
        if (m_values.at(row) != tail.at(row - first)) {
            m_values[row] = tail.at(row - first);
            emit dataChanged(index(static_cast<int>(row)), index(static_cast<int>(row)));
            changed = true;
        }
    if (after > before) {
        beginInsertRows({}, static_cast<int>(before), static_cast<int>(after - 1));
        m_values.append(tail.sliced(before - first));
        endInsertRows();
    } else if (before > after) {
        beginRemoveRows({}, static_cast<int>(after), static_cast<int>(before - 1));
        m_values.resize(after);
        endRemoveRows();
    }
    if (changed || m_values.size() != before)
        emit valuesChanged();
    if (m_values.size() != before)
        emit countChanged();
}

void KeyedListModel::setValue(qsizetype row, const QVariant& value)
{
    if (row < 0 || row >= m_values.size() || m_values.at(row) == value)
        return;
    m_values[row] = value;
    emit dataChanged(index(static_cast<int>(row)), index(static_cast<int>(row)));
    emit valuesChanged();
}

int KeyedListModel::rowCount(const QModelIndex& parent) const
{
    return parent.isValid() ? 0 : static_cast<int>(m_values.size());
}

QVariant KeyedListModel::data(const QModelIndex& index, int role) const
{
    if (!index.isValid() || index.row() >= m_values.size() || role != Qt::UserRole)
        return {};
    return m_values.at(index.row());
}

QHash<int, QByteArray> KeyedListModel::roleNames() const
{
    return { { Qt::UserRole, "modelData"_ba } };
}

}
