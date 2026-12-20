pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import QtQuick.Layouts

RowLayout {
    id: root

    required property string text
    property color color: KodosiTheme.accentStrong
    property bool busy: true
    property bool animate: true

    spacing: 7
    Accessible.role: Accessible.StaticText
    Accessible.name: text
    Accessible.ignored: !visible

    Loader {
        active: root.busy && root.visible
        visible: active
        sourceComponent: Spinner {
            animate: root.animate
            size: KodosiTheme.scaled(14)
        }
    }
    Text {
        Layout.fillWidth: true
        text: root.text
        color: root.color
        font.family: KodosiTheme.fontFamily
        font.pixelSize: KodosiTheme.fontFootnote
        font.weight: root.busy ? Font.DemiBold : Font.Normal
        elide: Text.ElideMiddle
        Accessible.ignored: true
    }
}
