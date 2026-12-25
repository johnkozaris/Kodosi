#pragma once

#include "controls/LightMesh.hpp"

#include <QColor>
#include <QQuickItem>
#include <QString>
#include <QtQml/qqmlregistration.h>

namespace kodosi {

class LightTrack : public QQuickItem {
    Q_OBJECT
    QML_ELEMENT
    Q_PROPERTY(QString mode MEMBER m_mode NOTIFY modeChanged FINAL)
    Q_PROPERTY(double fraction MEMBER m_fraction NOTIFY fractionChanged FINAL)
    Q_PROPERTY(double radius MEMBER m_radius NOTIFY radiusChanged FINAL)
    Q_PROPERTY(double lineWidth MEMBER m_lineWidth NOTIFY lineWidthChanged FINAL)
    Q_PROPERTY(bool tile MEMBER m_tile NOTIFY tileChanged FINAL)
    Q_PROPERTY(QColor light MEMBER m_light NOTIFY lightChanged FINAL)
    Q_PROPERTY(bool still MEMBER m_still NOTIFY stillChanged FINAL)

public:
    explicit LightTrack(QQuickItem* parent = nullptr);
    ~LightTrack() override;

signals:
    void modeChanged();
    void fractionChanged();
    void radiusChanged();
    void lineWidthChanged();
    void tileChanged();
    void lightChanged();
    void stillChanged();

protected:
    void geometryChange(const QRectF& newGeometry, const QRectF& oldGeometry) override;
    void itemChange(ItemChange change, const ItemChangeData& value) override;
    QSGNode* updatePaintNode(QSGNode* oldNode, UpdatePaintNodeData* data) override;

private:
    void refresh();
    void turnTo(double angle);

    QString m_mode = QStringLiteral("working");
    double m_fraction = 0;
    double m_radius = -1;
    double m_lineWidth = 2;
    bool m_tile = false;
    QColor m_light = QColor(Qt::transparent);
    bool m_still = false;
    double m_angle = 0;
    bool m_turning = false;
    light::Mesh m_mesh;
};

}
