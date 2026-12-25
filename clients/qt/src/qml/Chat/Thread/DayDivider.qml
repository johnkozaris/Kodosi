import Kodosi 1.0
import QtQuick

Item {
    id: root

    required property date date
    property Look look: KodosiTheme.look
    readonly property string label: Prose.day(date)

    implicitHeight: KodosiTheme.scaled(26)
    Accessible.role: Accessible.StaticText
    Accessible.name: label

    Rectangle {
        anchors.centerIn: parent
        width: day.implicitWidth + 20
        height: KodosiTheme.scaled(20)
        radius: height / 2
        color: KodosiTheme.alpha(root.look.ink, 0.07)

        Caption {
            id: day

            anchors.centerIn: parent
            text: root.label
            color: root.look.inkMuted
            font.weight: Font.Medium
        }
    }
}
