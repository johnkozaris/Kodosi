import Kodosi 1.0
import QtQuick

KMenu {
    id: root

    property var target: null
    property bool titled: false

    signal mentionChosen(var target)
    signal handOffChosen(var target)

    minimumWidth: 180

    Caption {
        visible: root.titled
        height: visible ? implicitHeight : 0
        leftPadding: 10
        topPadding: 4
        bottomPadding: 2
        text: root.target ? root.target.name : ""
        font.weight: Font.Medium
    }
    KMenuItem {
        text: qsTr("Mention")
        iconName: "at"
        onTriggered: root.mentionChosen(root.target)
    }
    KMenuItem {
        text: qsTr("Hand off")
        iconName: "turn"
        onTriggered: root.handOffChosen(root.target)
    }
}
