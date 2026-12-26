import Kodosi 1.0
import QtQuick
import QtQuick.Layouts

ColumnLayout {
    id: root

    property string title: ""
    property string message: ""
    property alias art: artSlot.data
    default property alias actions: actionRow.data

    spacing: 14

    Item {
        id: artSlot
        Layout.alignment: Qt.AlignHCenter
        implicitWidth: childrenRect.width
        implicitHeight: childrenRect.height
        visible: children.length > 0
    }
    ColumnLayout {
        Layout.fillWidth: true
        spacing: 5

        PlainLabel {
            text: root.title
            font.pixelSize: KodosiTheme.fontHeadline
            font.weight: Font.DemiBold
            horizontalAlignment: Text.AlignHCenter
            wraps: true
        }
        Footnote {
            Layout.maximumWidth: 340
            Layout.alignment: Qt.AlignHCenter
            visible: root.message.length > 0
            text: root.message
            horizontalAlignment: Text.AlignHCenter
            wraps: true
        }
    }
    KeyRow {
        id: actionRow
        Layout.alignment: Qt.AlignHCenter
        Layout.fillWidth: false
        Layout.maximumWidth: root.width
        Layout.topMargin: 4
        room: root.width
        visible: children.length > 0
    }
}
