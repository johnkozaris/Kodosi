import Kodosi 1.0
import QtQuick

/// A field whose words narrow a list down.
KTextField {
    id: root

    leftPadding: compact ? 29 : 35
    rightPadding: clearKey.visible ? clearKey.width + 8 : compact ? 10 : 12
    Accessible.name: placeholderText

    KIcon {
        x: root.compact ? 10 : 13
        anchors.verticalCenter: parent.verticalCenter
        size: KodosiTheme.scaled(root.compact ? 12 : 14)
        name: "search"
        color: KodosiTheme.inkFaint
    }
    KIconButton {
        id: clearKey

        anchors.right: parent.right
        anchors.rightMargin: 4
        anchors.verticalCenter: parent.verticalCenter
        visible: root.length > 0
        size: 20
        focusPolicy: Qt.NoFocus
        glyph: "close"
        Accessible.name: qsTr("Clear")
        onClicked: root.clear()
    }
}
