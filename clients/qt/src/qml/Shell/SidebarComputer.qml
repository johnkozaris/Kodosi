pragma ComponentBehavior: Bound
pragma Translator: "Sidebar"

import Kodosi 1.0
import QtQuick
import QtQuick.Layouts
import Kodosi.Models 1.0 as Models

/// The head of a computer's sessions in the sidebar.
KKey {
    id: root

    required property var group
    required property bool first
    required property bool folded
    /// What the folded computer holds.
    required property var sessions
    readonly property var machine: {
        if (!visible || root.group.owner)
            return null
        return Models.Devices.machines.find(entry => root.group.computer === "local"
            ? entry.own : !entry.own && entry.deviceId === root.group.computerId) || null
    }
    readonly property bool showActions: machine !== null
        && (hover.hovered || visualFocus || machineSettings.visualFocus || wakeMachine.visualFocus)

    signal settingsRequested

    height: first ? 26 : 42
    padding: 0
    underlined: true
    objectName: "sidebar.computer." + (root.group.computer || "")
    Accessible.name: root.group.computerOffline === true
        ? qsTr("%1 is offline").arg(root.group.computerTitle || "") : root.group.computerTitle || ""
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
            visible: !!root.group.owner
            name: root.group.owner || ""
            key: root.group.ownerUserId || ""
            size: 14
        }
        KIcon {
            visible: !root.group.owner
            size: KodosiTheme.scaled(13)
            name: Models.Devices.computerIcons[root.group.computerId || ""] || "machines"
            color: KodosiTheme.inkFaint
        }
        PlainLabel {
            Layout.fillWidth: true
            Layout.maximumWidth: Math.ceil(implicitWidth)
            text: root.group.computerTitle || ""
            color: root.hovered ? KodosiTheme.ink : KodosiTheme.inkMuted
            font.pixelSize: KodosiTheme.fontFootnote
            font.weight: Font.DemiBold
            elide: Text.ElideRight
        }
        KIcon {
            visible: root.group.computerOffline === true
            size: KodosiTheme.scaled(10)
            name: "offline"
            color: KodosiTheme.inkFaint
        }
        FoldTriangle { size: KodosiTheme.scaled(8); open: !root.folded }
        Item { Layout.fillWidth: true }
        FoldMarks {
            visible: root.folded && !root.showActions
            sessions: root.sessions
        }
        Row {
            visible: root.showActions
            spacing: 2

            KIconButton {
                id: wakeMachine

                readonly property var power: root.machine && root.machine.power || ({})
                size: 22
                glyph: "alarm"
                visible: power.away === "asleep" && power.canWake === true && Models.Devices.localDeviceEnrolled
                objectName: root.objectName + ".wake"
                Accessible.name: qsTranslate("MachinesSheet", "Wake")
                onClicked: Models.Devices.wake(root.machine.deviceId)
            }
            KIconButton {
                id: machineSettings

                size: 22
                glyph: "settings"
                objectName: root.objectName + ".settings"
                Accessible.name: qsTr("Machine settings")
                onClicked: root.settingsRequested()
            }
        }
    }
}
