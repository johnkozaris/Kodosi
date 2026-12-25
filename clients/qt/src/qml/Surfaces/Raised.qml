import Kodosi 1.0
import QtQuick
import QtQuick.Effects

Item {
    id: root

    property Look look: KodosiTheme.look
    property real radius: KodosiTheme.radiusLg
    property color fill: look.raised
    property int elevation: 1
    property bool rim: true
    property bool solid: false

    // Someone who has Qt draw without shaders sees no shadow.
    RectangularShadow {
        /// How far the card stands above the page.
        readonly property real distance: root.elevation === 1 ? 0.75 : root.elevation === 2 ? 2.5 : 5

        anchors.fill: parent
        offset: Qt.vector2d(distance * 1.2, distance * 3)
        spread: distance
        blur: distance * 3.6
        radius: root.radius
        color: KodosiTheme.alpha(root.look.shadow, (root.elevation === 1 ? 0.27 : root.elevation === 2 ? 0.36 : 0.46) * root.look.shadowStrength)
    }
    Rectangle {
        anchors.fill: parent
        radius: root.radius
        visible: root.rim
        gradient: Gradient {
            GradientStop {
                position: 0
                color: Qt.tint(Qt.tint(root.fill, root.look.highlight), KodosiTheme.alpha(root.look.hairline, 0.35))
            }
            GradientStop {
                position: 1
                color: Qt.tint(Qt.tint(root.fill, root.look.lowlight), KodosiTheme.alpha(root.look.hairline, 0.45))
            }
        }
    }
    Rectangle {
        id: face

        anchors.fill: parent
        anchors.margins: root.rim ? 1 : 0
        radius: Math.max(0, root.radius - (root.rim ? 1 : 0))
        color: root.fill

        Behavior on color { ColorAnimation { duration: KodosiTheme.motionHover } }

        Rectangle {
            readonly property real inset: Math.ceil(face.radius * 0.3) + 1

            x: inset
            y: inset
            width: face.width - 2 * inset
            height: face.height - 2 * inset
            visible: root.solid && face.color.a === 1 && width > 0 && height > 0
            color: face.color
        }
    }
}
