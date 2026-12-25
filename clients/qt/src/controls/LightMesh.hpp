#pragma once

#include <QColor>
#include <QPointF>
#include <QSGGeometry>
#include <QSizeF>

#include <array>
#include <cstdint>
#include <vector>

namespace kodosi {

/// The light that runs around a tile or a ring, as triangles.
namespace light {

inline constexpr int rays = 120;

[[nodiscard]] double glow(double degrees);
[[nodiscard]] double phase(std::int64_t milliseconds);

struct Shape {
    QSizeF size;
    double radius = -1;
    double lineWidth = 2;
    double pixel = 1;
    bool face = false;

    friend bool operator==(const Shape&, const Shape&) = default;
};

struct Look {
    bool progress = false;
    double fraction = 0;
    double angle = 0;
    QColor light;
    bool still = false;
};

struct Curve {
    std::vector<QPointF> points;
    std::vector<double> angles;
};

struct Section {
    double angle = 0;
    std::array<QPointF, 4> points;
};

class Mesh {
public:
    Mesh() = default;
    explicit Mesh(const Shape& shape);

    bool paint(const Look& look);

    [[nodiscard]] const Shape& shape() const { return m_shape; }
    [[nodiscard]] const std::vector<QSGGeometry::ColoredPoint2D>& vertices() const { return m_vertices; }
    [[nodiscard]] const std::vector<quint16>& indices() const { return m_indices; }

private:
    enum class Layout { None, Tile, Ring, Steady, Progress };

    [[nodiscard]] Section section(double degrees) const;
    [[nodiscard]] double pixelAngle(const Section& section) const;
    void warm(const Look& look);
    void turn(const Look& look);
    void meter(const Look& look);
    void steady(const Look& look);
    void index();

    Shape m_shape { QSizeF(0, 0) };
    QPointF m_centre;
    std::array<Curve, 4> m_edges;
    std::vector<Section> m_ring;
    std::vector<std::array<QPointF, 2>> m_face;
    std::vector<QSGGeometry::ColoredPoint2D> m_vertices;
    std::vector<quint16> m_indices;
    Layout m_layout = Layout::None;
};

}

}
