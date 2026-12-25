import Kodosi 1.0
import QtQuick
import QtQuick.Layouts
import Kodosi.Models 1.0 as Models

/// The name of a computer, what it does now, and the keys that wake it and put it to sleep.
RowLayout {
    id: root

    required property var machine

    signal sleepAsked()

    spacing: 14

    IconTile {
        iconName: Models.Devices.computerIcons[root.machine.deviceId || ""] || "machines"
        tint: root.machine.here === true ? KodosiTheme.accent : KodosiTheme.tileTeal
        size: 44
    }
    ColumnLayout {
        Layout.fillWidth: true
        spacing: 2

        PlainLabel {
            Layout.fillWidth: true
            text: root.machine.label || ""
            font.pixelSize: KodosiTheme.fontTitle
            font.weight: Font.DemiBold
        }
        Footnote {
            Layout.fillWidth: true
            visible: text.length > 0
            text: root.machine.kind || ""
        }
    }
    BreathingDot {
        visible: !!root.machine.busy
        color: KodosiTheme.glowOrange
    }
    Footnote {
        visible: !!root.machine.busy
        text: root.machine.busy === "testing" ? qsTr("Checking…") : qsTr("Waking…")
    }
    KButton {
        text: qsTr("Wake")
        variant: KButton.Primary
        visible: !root.machine.busy && root.machine.canWake === true && Models.Account.ready

        onClicked: Models.Devices.wake(root.machine.deviceId)
    }
    KButton {
        text: qsTr("Sleep…")
        visible: root.machine.canSleep === true

        onClicked: root.sleepAsked()
    }
}
