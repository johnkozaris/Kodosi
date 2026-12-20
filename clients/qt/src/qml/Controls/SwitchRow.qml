import Kodosi 1.0
import QtQuick

/// A row whose control is a switch. Like the switch, it shows the value it is given and asks for a change.
ListRow {
    id: root

    property bool on: false
    property string identifier: ""

    signal switched(bool wanted)

    KSwitch {
        on: root.on
        objectName: root.identifier
        Accessible.id: objectName
        Accessible.name: root.title
        Accessible.description: root.subtitle
        onSwitched: wanted => root.switched(wanted)
    }
}
