import Kodosi 1.0
import QtQuick

/// Something is new here, or goes on. It stands still, because it can stay for hours.
Rectangle {
    property real size: 8
    property color ring: "transparent"

    implicitWidth: size
    implicitHeight: size
    radius: width / 2
    color: KodosiTheme.accent
    border.width: ring.a > 0 ? 1.5 : 0
    border.color: ring
}
