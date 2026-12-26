import Kodosi 1.0
import QtQuick
import QtQuick.Shapes

Item {
    id: root

    property real size: 11
    property bool animate: true

    implicitWidth: size
    implicitHeight: size
    Accessible.ignored: true

    KShape {
        anchors.fill: parent

        ShapePath {
            strokeColor: KodosiTheme.hairline
            strokeWidth: 1.5
            fillColor: "transparent"
            PathAngleArc {
                centerX: root.size / 2
                centerY: root.size / 2
                radiusX: root.size / 2 - 0.75
                radiusY: radiusX
                startAngle: 0
                sweepAngle: 360
            }
        }
    }
    KShape {
        id: arc
        anchors.fill: parent

        Timer {
            interval: 50
            repeat: true
            running: root.animate && !KodosiTheme.reduceMotion && KodosiTheme.shown && root.visible
            onTriggered: arc.rotation = (arc.rotation + 360 * interval / 1600) % 360
        }

        ShapePath {
            strokeColor: KodosiTheme.accent
            strokeWidth: 1.5
            fillColor: "transparent"
            capStyle: ShapePath.RoundCap
            PathAngleArc {
                centerX: root.size / 2
                centerY: root.size / 2
                radiusX: root.size / 2 - 0.75
                radiusY: radiusX
                startAngle: -90
                sweepAngle: 100
            }
        }
    }
}
