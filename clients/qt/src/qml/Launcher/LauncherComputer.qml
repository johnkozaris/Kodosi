pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import Kodosi.Models 1.0 as Models

/// The computer that the launcher starts on. With only one there is nothing to choose.
Row {
    id: root

    required property string computer
    required property string name
    required property bool offline
    required property Look look
    readonly property alias dropdown: choices
    readonly property var computers: Models.Devices.computers
    readonly property var asleep: Models.Devices.asleep
    readonly property bool chooses: computer.length > 0 || computers.length > 0 || asleep.length > 0

    signal picked(string computer)

    function rows(): var {
        const row = (id, title) => ({ id: id || "menu.here", kind: "choice", icon: "device", glyph: Models.Devices.computerIcons[id],
            title: title, current: id === computer })
        return [row("", qsTr("This computer"))].concat(computers.map(entry => row(entry.deviceId, entry.label)), asleep.map(entry => {
            const waking = Models.Devices.power[entry.deviceId]?.busy === "waking"
            return { id: "menu.wake." + entry.deviceId, kind: waking ? "note" : "action", icon: "device",
                glyph: Models.Devices.computerIcons[entry.deviceId], working: waking,
                title: waking ? qsTr("Waking %1…").arg(entry.label) : qsTr("Wake %1").arg(entry.label) }
        }))
    }

    spacing: 5

    KKey {
        id: key

        readonly property bool lit: hovered || choices.opened

        anchors.verticalCenter: parent.verticalCenter
        visible: root.chooses
        Accessible.name: qsTr("Computer")
        Accessible.description: root.name
        give: 0.96
        tip: choices.opened ? "" : qsTr("Computer")
        radius: KodosiTheme.radiusSm
        focusInk: root.look.accent
        height: KodosiTheme.scaled(26)
        leftPadding: 8
        rightPadding: 8
        fill: lit ? root.look.bandHover : "transparent"
        onClicked: choices.toggle()

        contentItem: Row {
            spacing: 5

            KIcon {
                anchors.verticalCenter: parent.verticalCenter
                size: KodosiTheme.scaled(13)
                name: Models.Devices.computerIcons[root.computer] || "machines"
                color: root.look.inkMuted
            }
            Footnote {
                anchors.verticalCenter: parent.verticalCenter
                width: Math.min(implicitWidth, 150)
                text: root.name
                color: key.lit ? root.look.ink : root.look.inkMuted
            }
            KIcon {
                anchors.verticalCenter: parent.verticalCenter
                size: KodosiTheme.scaled(11)
                name: "chevron-down"
                color: choices.opened ? root.look.accent : root.look.inkMuted
                rotation: choices.opened ? 180 : 0

                Behavior on rotation { NumberAnimation { duration: KodosiTheme.motionSnappy; easing.type: Easing.OutCubic } }
            }
        }

        KeyPopup {
            id: choices
            gap: 6
            sourceComponent: PickerMenu {
                rows: root.rows()
                listWidth: 250
                onPicked: id => {
                    if (id.startsWith("menu.wake."))
                        return Models.Devices.wake(id.slice(10))
                    root.picked(id === "menu.here" ? "" : id)
                    close()
                }
            }
        }
    }
    KIcon {
        anchors.verticalCenter: parent.verticalCenter
        visible: !root.chooses
        size: KodosiTheme.scaled(13)
        name: Models.Devices.computerIcons[""]
        color: root.look.inkMuted
    }
    Footnote {
        anchors.verticalCenter: parent.verticalCenter
        visible: !root.chooses
        text: qsTr("This computer")
        color: root.look.inkMuted
    }
    Footnote {
        anchors.verticalCenter: parent.verticalCenter
        visible: root.offline
        text: "·"
        color: root.look.inkMuted
    }
    Footnote {
        anchors.verticalCenter: parent.verticalCenter
        visible: root.offline
        text: qsTr("Offline")
        color: root.look.caution
    }
    KButton {
        anchors.verticalCenter: parent.verticalCenter
        visible: root.offline && !Models.Account.online
        compact: true
        terminalLook: root.look
        variant: KButton.Ghost
        text: qsTr("Try again")
        onClicked: Models.Account.retryConnection()
    }
}
