pragma Translator: "ChatWork"

import Kodosi 1.0
import QtQuick

/// Shows or hides the steps under the chips.
KKey {
    id: root

    required property bool open
    required property int count
    property Look look: KodosiTheme.look

    horizontalPadding: 7
    implicitHeight: KodosiTheme.scaled(26)
    radius: height / 2
    focusInk: look.accentStrong
    text: open ? qsTr("Hide steps") : qsTr("All %n steps", "", count)
    Accessible.checkable: true
    Accessible.checked: open
    background: Rectangle {
        radius: height / 2
        color: root.hovered || root.open ? root.look.raised : "transparent"
    }
    contentItem: Row {
        spacing: 4

        PlainLabel {
            anchors.verticalCenter: parent.verticalCenter
            text: root.text
            color: root.look.inkFaint
            font.pixelSize: KodosiTheme.fontCaption
        }
        FoldTriangle {
            anchors.verticalCenter: parent.verticalCenter
            size: KodosiTheme.scaled(9)
            open: root.open
            color: root.look.inkFaint
        }
    }
}
