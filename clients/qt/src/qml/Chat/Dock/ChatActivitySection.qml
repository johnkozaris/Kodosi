import Kodosi 1.0
import QtQuick
import QtQuick.Layouts

/// A part of what the agent does now. A press on its line shows the whole list.
Bezel {
    id: root

    default property alias entries: column.data
    required property var list
    required property string title
    required property string hint
    required property Item summary
    property bool open: false

    Layout.fillWidth: true
    implicitHeight: column.implicitHeight + 4
    visible: list.length > 0
    radius: 13
    quiet: true
    fill: look.raised

    Column {
        id: column
        x: 10
        y: 2
        width: parent.width - 20

        KKey {
            width: parent.width
            implicitHeight: KodosiTheme.scaled(22)
            tip: Accessible.description
            focusInk: root.look.accentStrong
            Accessible.name: root.title
            Accessible.description: root.hint
            onClicked: root.open = !root.open
            contentItem: root.summary
        }
    }
}
