import Kodosi 1.0
import QtQuick

/// What someone can do with a computer in the sidebar.
KMenu {
    id: root

    property string computer: ""

    KMenuItem { text: qsTr("Machine settings"); iconName: "machines"; onTriggered: Ask.machines(root.computer) }
}
