import Kodosi 1.0
import QtQuick

Well {
    id: root

    property string iconName: ""

    implicitWidth: 44
    implicitHeight: 44
    radius: 13
    Accessible.ignored: true

    KIcon {
        anchors.centerIn: parent
        size: 20
        name: root.iconName
        color: root.look.inkMuted
    }
}
