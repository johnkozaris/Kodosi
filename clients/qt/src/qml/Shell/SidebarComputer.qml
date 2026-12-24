pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import QtQuick.Layouts
import Kodosi.Models 1.0 as Models

/// The head of a computer's sessions in the sidebar.
KKey {
    id: root

    required property var computer
    required property bool first
    required property bool folded
    /// What the folded computer holds.
    required property var sessions
    readonly property var machine: {
        if (root.computer.owner)
            return null
        const device = root.computer.deviceId || ""
        return Models.Devices.machines.find(entry => device ? !entry.own && entry.deviceId === device : entry.own) || null
    }
    readonly property bool showActions: machine !== null
        && (hover.hovered || visualFocus || machineSettings.visualFocus || wakeMachine.visualFocus)

    height: first ? 26 : 42
    padding: 0
    underlined: true
    Accessible.name: root.computer.away === true ? qsTr("%1 is offline").arg(root.computer.title || "") : root.computer.title || ""
    Accessible.description: root.folded ? qsTr("Collapsed") : qsTr("Expanded")

    contentItem: Item {}
    HoverHandler { id: hover }
    RowLayout {
        anchors.left: parent.left
        anchors.leftMargin: 8
        anchors.right: parent.right
        anchors.rightMargin: 4
        anchors.bottom: parent.bottom
        height: 26
        spacing: 6

        PersonAvatar {
            visible: !!root.computer.owner
            name: root.computer.owner?.name ?? ""
            key: root.computer.owner?.userId ?? ""
            size: 14
        }
        KIcon {
            visible: !root.computer.owner
            size: KodosiTheme.scaled(13)
            name: Models.Devices.computerIcons[root.computer.deviceId || ""] || "machines"
            color: KodosiTheme.inkFaint
        }
        Footnote {
            Layout.fillWidth: true
            Layout.maximumWidth: Math.ceil(implicitWidth)
            text: root.computer.title || ""
            color: root.hovered ? KodosiTheme.ink : KodosiTheme.inkMuted
            font.weight: Font.DemiBold
        }
        KIcon {
            visible: root.computer.away === true
            size: KodosiTheme.scaled(10)
            name: "offline"
            color: KodosiTheme.inkFaint
        }
        FoldTriangle { size: KodosiTheme.scaled(8); open: !root.folded }
        Item { Layout.fillWidth: true }
        Loader {
            active: root.folded && !root.showActions
            visible: active
            sourceComponent: FoldMarks { sessions: root.sessions }
        }
        Row {
            visible: root.showActions
            spacing: 2

            KIconButton {
                id: wakeMachine

                readonly property var power: root.machine && root.machine.power || ({})
                size: 22
                glyph: "alarm"
                visible: power.away === "asleep" && power.canWake === true && Models.Account.ready
                Accessible.name: qsTranslate("MachinesSheet", "Wake")
                onClicked: Models.Devices.wake(root.machine.deviceId)
            }
            KIconButton {
                id: machineSettings

                size: 22
                glyph: "settings"
                Accessible.name: qsTr("Machine settings")
                onClicked: Ask.machines(root.machine.deviceId)
            }
        }
    }
}
