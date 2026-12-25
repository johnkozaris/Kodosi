#include "controls/LightTrack.hpp"
#include "controls/SignClock.hpp"

#include <QDateTime>
#include <QQuickWindow>
#include <QSGGeometryNode>
#include <QSGVertexColorMaterial>

#include <algorithm>

using namespace Qt::StringLiterals;

namespace kodosi {

LightTrack::LightTrack(QQuickItem* parent)
    : QQuickItem(parent)
{
    setFlag(ItemHasContents);
    for (const auto signal : { &LightTrack::fractionChanged, &LightTrack::radiusChanged, &LightTrack::lineWidthChanged,
             &LightTrack::tileChanged, &LightTrack::lightChanged })
        connect(this, signal, this, &QQuickItem::update);
    connect(this, &LightTrack::modeChanged, this, &LightTrack::refresh);
    connect(this, &LightTrack::stillChanged, this, &LightTrack::refresh);
}

LightTrack::~LightTrack()
{
    if (m_turning)
        SignClock::leave(this);
}

void LightTrack::geometryChange(const QRectF& newGeometry, const QRectF& oldGeometry)
{
    QQuickItem::geometryChange(newGeometry, oldGeometry);
    if (newGeometry.size() != oldGeometry.size())
        refresh();
}

void LightTrack::itemChange(ItemChange change, const ItemChangeData& value)
{
    QQuickItem::itemChange(change, value);
    if (change == ItemVisibleHasChanged || change == ItemSceneChange)
        refresh();
    else if (change == ItemDevicePixelRatioHasChanged)
        update();
}

void LightTrack::refresh()
{
    const bool turns = m_mode != "progress"_L1 && !m_still && isVisible() && window() != nullptr
        && width() > 0 && height() > 0;
    if (turns != m_turning) {
        m_turning = turns;
        if (turns)
            SignClock::join(this, [this](const std::int64_t now) { turnTo(light::phase(now)); });
        else
            SignClock::leave(this);
    }
    if (turns)
        m_angle = light::phase(QDateTime::currentMSecsSinceEpoch());
    update();
}

void LightTrack::turnTo(double angle)
{
    if (angle == m_angle)
        return;
    m_angle = angle;
    update();
}

QSGNode* LightTrack::updatePaintNode(QSGNode* oldNode, UpdatePaintNodeData*)
{
    const light::Shape shape { size(), m_radius, m_lineWidth,
        window() != nullptr ? 1 / window()->effectiveDevicePixelRatio() : 1, m_tile };
    if (!(shape == m_mesh.shape()))
        m_mesh = light::Mesh(shape);
    const bool reindexed
        = m_mesh.paint({ m_mode == "progress"_L1, m_fraction, m_angle, m_light, m_still });
    const auto& vertices = m_mesh.vertices();
    const auto& indices = m_mesh.indices();
    if (vertices.empty() || indices.empty()) {
        delete oldNode;
        return nullptr;
    }
    auto* node = static_cast<QSGGeometryNode*>(oldNode);
    if (node == nullptr) {
        node = new QSGGeometryNode;
        auto* geometry
            = new QSGGeometry(QSGGeometry::defaultAttributes_ColoredPoint2D(), 0, 0, QSGGeometry::UnsignedShortType);
        geometry->setDrawingMode(QSGGeometry::DrawTriangles);
        geometry->setVertexDataPattern(QSGGeometry::DynamicPattern);
        node->setGeometry(geometry);
        node->setFlag(QSGNode::OwnsGeometry);
        auto* material = new QSGVertexColorMaterial;
        material->setFlag(QSGMaterial::NoBatching);
        node->setMaterial(material);
        node->setFlag(QSGNode::OwnsMaterial);
    }
    auto* geometry = node->geometry();
    const auto vertexCount = static_cast<int>(vertices.size());
    const auto indexCount = static_cast<int>(indices.size());
    const bool resized = geometry->vertexCount() != vertexCount || geometry->indexCount() != indexCount;
    if (resized)
        geometry->allocate(vertexCount, indexCount);
    if (resized || reindexed)
        std::copy(indices.begin(), indices.end(), geometry->indexDataAsUShort());
    std::copy(vertices.begin(), vertices.end(), geometry->vertexDataAsColoredPoint2D());
    node->markDirty(QSGNode::DirtyGeometry);
    return node;
}

}
