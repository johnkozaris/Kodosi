#pragma once

#include "presentation/DesktopStateModel.hpp"

#include <QAbstractListModel>
#include <QHash>
#include <QRectF>
#include <QSizeF>
#include <QStringList>
#include <QVector>

namespace kodosi {

class SessionTilingLayoutModel final : public QAbstractListModel {
    Q_OBJECT
    Q_PROPERTY(
        qreal viewportWidth
        READ viewportWidth
        WRITE setViewportWidth
        NOTIFY viewportChanged
        FINAL)
    Q_PROPERTY(
        qreal viewportHeight
        READ viewportHeight
        WRITE setViewportHeight
        NOTIFY viewportChanged
        FINAL)
    Q_PROPERTY(qreal contentHeight READ contentHeight NOTIFY geometryChanged FINAL)
    Q_PROPERTY(
        qreal accessibilityTextScale
        READ accessibilityTextScale
        WRITE setAccessibilityTextScale
        NOTIFY accessibilityTextScaleChanged
        FINAL)

public:
    enum class EntryType {
        Tile,
        Divider,
    };
    Q_ENUM(EntryType)

    enum Role {
        EntryTypeRole = Qt::UserRole + 1,
        StableIdRole,
        SessionIdRole,
        XRole,
        YRole,
        WidthRole,
        HeightRole,
        VisibleRole,
        OrientationRole,
        PercentageRole,
    };
    Q_ENUM(Role)

    explicit SessionTilingLayoutModel(QObject* parent = nullptr);

    [[nodiscard]] int rowCount(const QModelIndex& parent = {}) const override;
    [[nodiscard]] QVariant data(const QModelIndex& index, int role) const override;
    [[nodiscard]] QHash<int, QByteArray> roleNames() const override;

    [[nodiscard]] qreal viewportWidth() const noexcept { return m_viewportWidth; }
    [[nodiscard]] qreal viewportHeight() const noexcept { return m_viewportHeight; }
    [[nodiscard]] qreal contentHeight() const noexcept { return m_contentHeight; }
    [[nodiscard]] qreal accessibilityTextScale() const noexcept { return m_accessibilityTextScale; }
    [[nodiscard]] QSizeF nextTerminalSize() const;

    void setViewportWidth(qreal width);
    void setViewportHeight(qreal height);
    void setStage(QStringList sessionIds, QString selected, DesktopStateModel::StageLayoutMode mode);
    void setAccessibilityTextScale(qreal scale);

    Q_INVOKABLE [[nodiscard]] QString neighbor(const QString& sessionId, const QString& direction) const;
    Q_INVOKABLE [[nodiscard]] qreal adjustDivider(
        const QString& stableId,
        qreal deltaPixels);

signals:
    void viewportChanged();
    void accessibilityTextScaleChanged();
    void geometryChanged();

private:
    struct Entry {
        EntryType type = EntryType::Tile;
        QString stableId;
        QString sessionId;
        qreal x = 0;
        qreal y = 0;
        qreal width = 0;
        qreal height = 0;
        qreal percentage = 0;
        Qt::Orientation orientation = Qt::Horizontal;
        int boundaryRow = -1;
        int boundaryColumn = -1;
        bool visible = false;

        bool operator==(const Entry&) const = default;
    };

    struct Grid {
        int count = 0;
        int columns = 0;
        int rows = 0;
        qreal width = 0;
        qreal height = 0;
        qreal rowSpace = 0;

        [[nodiscard]] int cells(int row) const;
        [[nodiscard]] qreal columnSpace(int row) const;
    };

    Grid m_grid;
    QVector<Entry> m_entries;
    QStringList m_stagedSessionIds;
    QString m_selectedSessionId;
    QVector<QVector<qreal>> m_columnProportions;
    QVector<qreal> m_rowProportions;
    QHash<QString, QRectF> m_lastGridTileGeometry;
    qreal m_viewportWidth = 0;
    qreal m_viewportHeight = 0;
    qreal m_contentHeight = 0;
    qreal m_accessibilityTextScale = 1;
    DesktopStateModel::StageLayoutMode m_layoutMode =
        DesktopStateModel::StageLayoutMode::Focus;

    [[nodiscard]] qreal minimumTileHeight() const noexcept;
    [[nodiscard]] Grid gridFor(int count) const;
    void rebuild(bool sessionsChanged = false);
    void synchronizeEntries(const QVector<Entry>& entries);
    [[nodiscard]] QVector<Entry> buildEntries();
    [[nodiscard]] int adaptiveColumnCount(
        int sessionCount,
        qreal width,
        qreal height) const;
};

}
