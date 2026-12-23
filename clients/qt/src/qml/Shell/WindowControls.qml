import Kodosi 1.0
import QtQuick
import QtQuick.Controls.Basic

Row {
    id: root

    readonly property var host: Window.window
    readonly property bool maximized: host !== null && host.visibility === Window.Maximized

    component Control: KIconButton {
        required property string label

        activeFocusOnTab: false
        focusPolicy: Qt.NoFocus
        Accessible.name: label
    }

    spacing: 4

    Control {
        glyph: "minimize"
        label: qsTr("Minimize")
        onClicked: root.host.showMinimized()
    }
    Control {
        glyph: root.maximized ? "restore" : "maximize"
        label: root.maximized ? qsTr("Restore") : qsTr("Maximize")
        onClicked: root.maximized ? root.host.showNormal() : root.host.showMaximized()
    }
    Control {
        glyph: "close"
        label: qsTr("Close")
        destructive: true
        onClicked: root.host.close()
    }
}
