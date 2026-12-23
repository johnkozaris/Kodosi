#pragma once

#include "presentation/DesktopStateModel.hpp"
#include "presentation/KeyedListModel.hpp"

#include <QHash>
#include <QRectF>
#include <QSizeF>
#include <QStringList>

namespace kodosi {

/// Where each session of the stage stands, and the dividers between them.
class SessionTilingLayoutModel final : public KeyedListModel {
    Q_OBJECT
    Q_PROPERTY(QSizeF viewport MEMBER m_viewport NOTIFY viewportChanged FINAL)
    Q_PROPERTY(qreal contentHeight MEMBER m_contentHeight NOTIFY contentHeightChanged FINAL)

public:
    SessionTilingLayoutModel();

    void setStage(const QStringList& sessionIds, const QString& selected, DesktopStateModel::StageLayoutMode mode);
    /// The size that the terminal of one more session gets.
    [[nodiscard]] QSizeF nextTerminalSize() const;

    Q_INVOKABLE [[nodiscard]] QString neighbor(const QString& sessionId, const QString& direction) const;
    /// Moves the divider above a row, or the one before a column of it. Gives how far it went.
    Q_INVOKABLE qreal moveDivider(int row, int column, qreal pixels);

signals:
    void viewportChanged();
    void contentHeightChanged();

private:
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

    QSizeF m_viewport;
    qreal m_contentHeight = 0;
    QStringList m_sessions;
    QString m_selected;
    DesktopStateModel::StageLayoutMode m_mode = DesktopStateModel::Focus;
    Grid m_grid;
    /// How the space is shared out. The parts add up to 1.
    QList<qreal> m_rows;
    QList<QList<qreal>> m_columns;
    /// Where the sessions stand in the grid. A session that is out of sight keeps its size, so its program sees no change.
    QHash<QString, QRectF> m_tiles;

    [[nodiscard]] Grid gridFor(int count) const;
    void rebuild(bool even);
};

}
