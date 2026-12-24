import QtQuick
import QtQuick.Shapes

/// A drawing that stays within its bounds.
Shape {
    preferredRendererType: Shape.CurveRenderer
    // Without a graphics card, Qt draws a shape that a list has scrolled out of sight over whatever is there.
    layer.enabled: GraphicsInfo.api === GraphicsInfo.Software
}
