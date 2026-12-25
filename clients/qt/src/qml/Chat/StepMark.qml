pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick

Rectangle {
    id: root

    property Look look: KodosiTheme.look
    property bool framed: true
    property real plateSize: 20

    x: -24
    anchors.verticalCenter: parent.verticalCenter
    width: 22
    height: width
    radius: KodosiTheme.radiusXs + 2
    color: look.ground

    Raised {
        visible: root.framed
        anchors.centerIn: parent
        width: root.plateSize
        height: width
        radius: KodosiTheme.radiusXs
        look: root.look
        fill: look.raised
    }
}
