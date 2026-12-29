import Kodosi 1.0
import QtQuick
import QtQuick.Shapes

/// A drawing that stays within its bounds.
Shape {
    id: root

    preferredRendererType: Shape.CurveRenderer
    // Without a graphics card, Qt draws a shape that a list has scrolled out of sight over whatever is there.
    layer.enabled: GraphicsInfo.api === GraphicsInfo.Software
    layer.sourceRect: KodosiTheme.softwareLayerRect(root)
}
