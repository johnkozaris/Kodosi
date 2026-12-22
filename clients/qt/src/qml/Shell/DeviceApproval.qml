pragma ComponentBehavior: Bound
pragma Translator: "DeviceSettings"

import Kodosi 1.0
import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts
import Kodosi.Models 1.0 as Models

/// The steps that let this computer into a signed-in account: a code for another device, the recovery
/// key, or a fresh start. The sign-in sheet shows it as its last step, and Settings while it is open.
ColumnLayout {
    id: root

    readonly property bool waiting: Models.Devices.approvalCode.length > 0
    readonly property bool resetWaits: Models.Devices.pendingReset.thisDevice === true
    /// In a narrow place, such as the sign-in sheet, the choices stand one below the other.
    readonly property bool narrow: width < 520
    property bool recovering: false

    spacing: 16

    onVisibleChanged: if (!visible) recovering = false
    onWaitingChanged: if (waiting) recovering = false
    onResetWaitsChanged: if (resetWaits) recovering = false

    EmptyState {
        Layout.fillWidth: true
        title: root.waiting ? qsTr("Scan or type this code on one of your devices") : qsTr("Approve this computer")
        message: root.waiting ? qsTr("On that device, open Settings and choose Add a device.")
            : root.resetWaits ? qsTr("This computer can start fresh after %1. Until then, your other devices can stop it. If you still have one of them, approve this computer with it instead, and keep your friends and projects.").arg(Models.Devices.resetReadyAt)
            : qsTr("One of your devices must approve this computer once.")
    }
    ScanCode {
        Layout.alignment: Qt.AlignHCenter
        Layout.preferredWidth: 200
        Layout.preferredHeight: 200
        visible: root.waiting && Models.Devices.approvalQr.length > 0
        rows: Models.Devices.approvalQr
        Accessible.name: qsTr("QR code of this code")
        objectName: "panel.settings.enrollment.qr"
        Accessible.id: objectName
    }
    CodeKeys {
        Layout.alignment: Qt.AlignHCenter
        visible: root.waiting
        room: root.width
        code: Models.Devices.approvalCode
        Accessible.name: qsTr("Device approval code") + " " + Models.Devices.approvalCode
        objectName: "panel.settings.enrollment.reason"
        Accessible.id: objectName
    }
    GridLayout {
        Layout.alignment: Qt.AlignHCenter
        Layout.fillWidth: root.narrow
        columns: root.narrow ? 1 : 4
        columnSpacing: 8
        rowSpacing: 8

        KButton {
            Accessible.id: objectName
            Layout.fillWidth: root.narrow
            variant: root.waiting ? KButton.Ghost : KButton.Primary
            objectName: "panel.settings.enrollment"
            text: root.waiting ? qsTr("Cancel") : qsTr("Get a code")
            visible: !root.resetWaits

            onClicked: root.waiting ? Models.Devices.cancelApproval() : Models.Devices.requestApproval()
        }
        KButton {
            Accessible.id: objectName
            Layout.fillWidth: root.narrow
            objectName: "panel.settings.use-recovery-key"
            text: qsTr("Use my recovery key")
            visible: !root.waiting && !root.recovering && !root.resetWaits

            onClicked: root.recovering = true
        }
        KButton {
            Accessible.id: objectName
            Layout.fillWidth: root.narrow
            objectName: "panel.settings.start-fresh"
            text: root.resetWaits ? qsTr("Start fresh") : qsTr("Start fresh…")
            variant: root.resetWaits ? KButton.Primary : KButton.Ghost
            visible: !root.waiting

            onClicked: root.resetWaits ? Models.Devices.startFresh() : startFresh.open()
        }
        KButton {
            Accessible.id: objectName
            Layout.fillWidth: root.narrow
            objectName: "panel.settings.stop-reset"
            text: qsTr("Do not start fresh")
            variant: KButton.Ghost
            visible: root.resetWaits

            onClicked: Models.Devices.stopReset()
        }
    }
    Loader {
        Layout.alignment: Qt.AlignHCenter
        Layout.fillWidth: true
        Layout.maximumWidth: 468
        active: root.recovering
        visible: active

        sourceComponent: RowLayout {
            spacing: 8

            KTextField {
                id: recoveryKeyField

                Accessible.id: objectName
                Accessible.name: qsTr("Recovery key")
                Layout.fillWidth: true
                Layout.preferredHeight: 30
                echoMode: TextInput.Password
                passwordMaskDelay: 0
                inputMethodHints: Qt.ImhHiddenText | Qt.ImhSensitiveData | Qt.ImhNoPredictiveText
                font.family: "monospace"
                objectName: "panel.settings.recovery-key"
                placeholderText: qsTr("Recovery key")
                onAccepted: if (recover.enabled) recover.clicked()
            }
            KButton {
                id: recover

                Accessible.id: objectName
                compact: true
                variant: KButton.Primary
                enabled: recoveryKeyField.text.trim().length > 0
                objectName: "panel.settings.recover"
                text: qsTr("Approve")

                onClicked: {
                    Models.Devices.useRecoveryKey(recoveryKeyField.text.trim());
                    root.recovering = false;
                }
            }
        }
    }
    PlainLabel {
        Layout.fillWidth: true
        visible: Models.Devices.notice.length > 0
        text: Models.Devices.notice
        color: KodosiTheme.inkMuted
        font.pixelSize: KodosiTheme.fontFootnote
        horizontalAlignment: Text.AlignHCenter
        wrapMode: Text.WordWrap
    }
    Connections {
        function onAccountDataCleared() { root.recovering = false; }

        target: Models.AppState
    }
    KDialog {
        id: startFresh

        destructive: true
        objectName: "panel.settings.start-fresh.confirmation"
        standardButtons: Dialog.Ok | Dialog.Cancel
        title: qsTr("Start fresh on this computer?")

        onAccepted: Models.Devices.startFresh()
        onOpened: standardButton(Dialog.Ok).text = qsTr("Start fresh")

        PlainLabel {
            color: KodosiTheme.inkMuted
            text: qsTr("Your other devices lose access until you approve them again from this computer. Friends must trust you again, and you make your projects again. When your account has devices, this computer waits a day. If you have another device or a recovery key, cancel and use it: you keep your friends and projects.")
            width: 380
            wrapMode: Text.WordWrap
        }
    }
}
