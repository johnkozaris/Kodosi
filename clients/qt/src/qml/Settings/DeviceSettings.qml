pragma ComponentBehavior: Bound
import Kodosi 1.0
import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts
import Kodosi.Models 1.0 as Models

ColumnLayout {
    id: root

    readonly property var reset: Models.Devices.pendingReset
    readonly property bool resetAsked: reset.resetId !== undefined && reset.thisDevice !== true
    property bool copied: false

    /// Someone came here to approve a device: the keyboard goes to the code field, once.
    function takeCodeFocus(): void {
        if (!Models.DesktopState.focusesDeviceCode)
            return;
        Models.DesktopState.focusesDeviceCode = false;
        code.forceActiveFocus();
    }

    spacing: 18

    Component.onCompleted: takeCodeFocus()
    Component.onDestruction: Models.Devices.dropApproval()
    onVisibleChanged: if (!visible) Models.Devices.dropApproval()

    Connections {
        function onFocusesDeviceCodeChanged() {
            root.takeCodeFocus();
        }

        target: Models.DesktopState
    }
    ColumnLayout {
        Layout.fillWidth: true
        Layout.topMargin: 10
        spacing: 16
        visible: !Models.Devices.localDeviceEnrolled

        Row {
            Layout.alignment: Qt.AlignHCenter
            spacing: 14

            IconTile { iconName: "pair"; tint: KodosiTheme.tileGraphite; size: 44 }
            Row {
                anchors.verticalCenter: parent.verticalCenter
                spacing: 5

                SignPhase {
                    id: pulse
                    period: 1250
                    running: approval.waiting && !KodosiTheme.reduceMotion && KodosiTheme.shown
                }
                Repeater {
                    model: 3
                    Rectangle {
                        required property int index
                        readonly property real at: pulse.value * pulse.period - index * 190

                        anchors.verticalCenter: parent.verticalCenter
                        width: 5
                        height: 5
                        radius: 2.5
                        color: KodosiTheme.accent
                        opacity: !pulse.running || at < 0 || at >= 550 ? 0.3
                            : at < 275 ? 0.3 + 0.7 * at / 275
                            : 1 - 0.7 * (at - 275) / 275
                    }
                }
            }
            IconTile { iconName: Models.Devices.computerIcons[""]; tint: KodosiTheme.accent; size: 44 }
        }
        DeviceApproval {
            id: approval
            Layout.fillWidth: true
        }
    }
    ListGroup {
        Layout.fillWidth: true
        visible: Models.Devices.localDeviceEnrolled && root.resetAsked
        title: qsTr("%1 asked to start fresh").arg(root.reset.deviceLabel ?? "")
        footer: qsTr("If nobody stops it, it can start fresh after %1, and all your devices lose access. Stop it unless you asked for it.").arg(Models.Devices.resetReadyAt)

        ListRow {
            iconName: "warning"
            tint: KodosiTheme.danger
            title: root.reset.deviceLabel ?? ""

            KButton {
                Accessible.id: objectName
                compact: true
                variant: KButton.Primary
                objectName: "panel.settingsView.reset.stop"
                text: qsTr("Stop it")

                onClicked: Models.Devices.stopReset()
            }
        }
    }
    ListGroup {
        Layout.fillWidth: true
        visible: Models.Devices.devices.length > 0
        title: qsTr("Your devices")

        Repeater {
            model: Models.Devices.devices

            delegate: ListRow {
                id: deviceRow

                required property var modelData
                readonly property bool self: modelData.deviceId === Models.Devices.selfDeviceId
                readonly property bool recoveryKey: modelData.recoveryKey === true

                iconName: recoveryKey ? "key" : Models.Devices.computerIcons[modelData.deviceId] || "pair"
                tint: self ? KodosiTheme.accent : KodosiTheme.tileTeal
                title: recoveryKey ? qsTr("Recovery key") : deviceRow.modelData.label
                subtitle: recoveryKey ? qsTr("Approves a new device when you have no other device") : ""

                Tag { visible: deviceRow.self; text: qsTr("This computer"); tone: Tag.Accent }
                KIconButton {
                    Accessible.id: objectName
                    Accessible.name: qsTr("Remove…")
                    destructive: true
                    glyph: "minus-circle"
                    objectName: "panel.settingsView.remove" + "." + deviceRow.modelData.deviceId
                    visible: Models.Devices.localDeviceEnrolled && !deviceRow.self

                    onClicked: {
                        revoke.deviceId = deviceRow.modelData.deviceId;
                        revoke.label = deviceRow.title;
                        revoke.removesRecoveryKey = deviceRow.recoveryKey;
                        revoke.open();
                    }
                }
            }
        }
    }
    ListGroup {
        Layout.fillWidth: true
        visible: Models.Devices.localDeviceEnrolled
        title: qsTr("Add a device")
        footer: qsTr("A new phone scans a code from this computer. For another device, type the code that it shows.")

        Repeater {
            model: Models.Devices.requests

            delegate: ListRow {
                required property var modelData

                title: modelData.deviceLabel
                subtitle: qsTr("Waiting for approval")

                StatusSign { session: ({ sign: "hand", asks: true, signLabel: qsTr("Needs your approval") }) }
            }
        }
        ListRow {
            title: qsTr("A new phone scans a code")

            KButton {
                Accessible.id: objectName
                compact: true
                objectName: "panel.settingsView.offer-device"
                text: qsTr("Show a code")

                onClicked: {
                    Models.Devices.offer();
                    offer.open();
                }
            }
        }
        ListRow {
            title: qsTr("Code")

            KTextField {
                id: code

                Accessible.id: objectName
                Accessible.name: qsTr("Device approval code")
                Layout.preferredWidth: 180
                Layout.preferredHeight: 30
                font.family: "monospace"
                objectName: "panel.settingsView.code"
                placeholderText: qsTr("Code")
                enabled: !Models.Devices.checking
                onVisibleChanged: if (!visible) clear()
                onAccepted: if (approve.enabled) approve.clicked()
            }
            KButton {
                id: approve
                Accessible.id: objectName
                compact: true
                variant: KButton.Primary
                enabled: !Models.Devices.checking && code.text.trim().length > 0
                working: Models.Devices.checking
                objectName: "panel.settingsView.approve-device"
                text: qsTr("Approve")

                onClicked: {
                    if (Models.Devices.approve(code.text.trim()))
                        code.clear();
                }
            }
        }
    }
    ListGroup {
        Layout.fillWidth: true
        visible: Models.Devices.localDeviceEnrolled
        title: qsTr("If you lose all your devices")
        footer: qsTr("A recovery key approves a new device when you have no other device.")

        ListRow {
            title: qsTr("Recovery key")

            KButton {
                Accessible.id: objectName
                compact: true
                objectName: "panel.settingsView.recovery-key"
                text: Models.Devices.hasRecoveryKey ? qsTr("Make a new key…") : qsTr("Make a recovery key")

                onClicked: Models.Devices.hasRecoveryKey ? replaceRecoveryKey.open() : Models.Devices.makeRecoveryKey()
            }
        }
    }
    Connections {
        target: Models.Devices

        function onChanged() {
            if (Models.Devices.newRecoveryKey.length > 0 && !newRecoveryKey.opened) {
                root.copied = false;
                newRecoveryKey.open();
            } else if (Models.Devices.newRecoveryKey.length === 0 && newRecoveryKey.visible) {
                newRecoveryKey.close();
            }
            if (Models.Devices.offerState.length === 0 && offer.opened)
                offer.close();
        }
    }
    KDialog {
        id: offer

        readonly property string phase: Models.Devices.offerState
        readonly property bool showing: phase === "requesting" || phase === "shown"

        function nameClose(): void {
            const close = standardButton(Dialog.Close);
            if (close)
                close.text = phase === "approved" ? qsTr("Done")
                    : phase === "ended" || phase === "failed" ? qsTr("Close") : qsTr("Cancel");
        }

        objectName: "panel.settings.offer"
        standardButtons: Dialog.Close
        title: phase === "approved" ? "" : qsTr("Add a phone")

        onClosed: Models.Devices.endOffer()
        onPhaseChanged: nameClose()
        onOpened: nameClose()

        ColumnLayout {
            spacing: 16

            PlainLabel {
                Layout.fillWidth: true
                Layout.preferredWidth: 340
                visible: offer.showing
                color: KodosiTheme.inkMuted
                horizontalAlignment: Text.AlignHCenter
                text: qsTr("On the new phone, open Kodosi and sign in. Then choose Scan the code on your computer.")
                wrapMode: Text.WordWrap
            }
            ScanCode {
                Layout.alignment: Qt.AlignHCenter
                Layout.preferredWidth: 240
                Layout.preferredHeight: 240
                visible: offer.showing
                rows: Models.Devices.offerQr
                Accessible.name: qsTr("QR code for the new phone")
                objectName: "panel.settings.offer.qr"
                Accessible.id: objectName
            }
            PlainLabel {
                Layout.fillWidth: true
                Layout.preferredWidth: 340
                visible: offer.showing
                color: KodosiTheme.inkFaint
                font.pixelSize: KodosiTheme.fontFootnote
                horizontalAlignment: Text.AlignHCenter
                text: qsTr("Waiting for the phone")
            }
            IconTile {
                Layout.alignment: Qt.AlignHCenter
                Layout.topMargin: 12
                visible: offer.phase === "approved"
                iconName: "check"
                tint: KodosiTheme.ready
                size: 48
            }
            PlainLabel {
                Accessible.id: objectName
                Layout.fillWidth: true
                Layout.preferredWidth: 340
                visible: offer.phase === "approved" || offer.phase === "ended"
                font.pixelSize: KodosiTheme.fontHeadline + 2
                font.weight: Font.DemiBold
                horizontalAlignment: Text.AlignHCenter
                objectName: "panel.settings.offer.result"
                text: offer.phase === "ended" ? qsTr("This code no longer works.")
                    : Models.Devices.offerDetail.length > 0 ? qsTr("%1 is approved.").arg(Models.Devices.offerDetail)
                    : qsTr("The device is approved.")
                wrapMode: Text.WordWrap
            }
            PlainLabel {
                Layout.fillWidth: true
                Layout.preferredWidth: 340
                visible: offer.phase === "approved"
                color: KodosiTheme.inkMuted
                horizontalAlignment: Text.AlignHCenter
                text: qsTr("It can use your sessions and projects now.")
                wrapMode: Text.WordWrap
            }
            PlainLabel {
                Accessible.id: objectName
                Layout.fillWidth: true
                Layout.preferredWidth: 340
                visible: offer.phase === "failed"
                color: KodosiTheme.danger
                horizontalAlignment: Text.AlignHCenter
                objectName: "panel.settings.offer.error"
                text: Models.Devices.offerDetail
                wrapMode: Text.WordWrap
            }
            KButton {
                Accessible.id: objectName
                Layout.alignment: Qt.AlignHCenter
                visible: offer.phase === "ended" || offer.phase === "failed"
                variant: KButton.Primary
                objectName: "panel.settings.offer.again"
                text: qsTr("Show a new code")

                onClicked: Models.Devices.offer()
            }
        }
    }
    KDialog {
        visible: root.visible && Models.Devices.checkedLabel.length > 0
        objectName: "panel.settings.approve.confirmation"
        standardButtons: Dialog.Ok | Dialog.Cancel
        title: qsTr("Approve %1?").arg(Models.Devices.checkedLabel)

        onAccepted: Models.Devices.confirmApproval()
        onRejected: Models.Devices.dropApproval()
        onOpened: standardButton(Dialog.Ok).text = qsTr("Approve")

        PlainLabel {
            color: KodosiTheme.inkMuted
            text: qsTr("It gets all your sessions, projects and friends. Approve it only if you have that device with you.")
            width: 380
            wrapMode: Text.WordWrap
        }
    }
    KDialog {
        id: replaceRecoveryKey

        objectName: "panel.settings.recovery-key.replace"
        standardButtons: Dialog.Ok | Dialog.Cancel
        title: qsTr("Make a new recovery key?")

        onAccepted: Models.Devices.makeRecoveryKey()
        onOpened: standardButton(Dialog.Ok).text = qsTr("Make a new key")

        PlainLabel {
            color: KodosiTheme.inkMuted
            text: qsTr("The recovery key that you have now stops working.")
            width: 340
            wrapMode: Text.WordWrap
        }
    }
    KDialog {
        id: newRecoveryKey

        closePolicy: Popup.NoAutoClose
        objectName: "panel.settings.recovery-key.new"
        standardButtons: Dialog.Ok
        title: qsTr("Your recovery key")

        onClosed: Models.Devices.forgetNewRecoveryKey()
        onOpened: standardButton(Dialog.Ok).text = qsTr("I saved it")

        ColumnLayout {
            spacing: 14
            width: 400

            PlainLabel {
                Layout.fillWidth: true
                color: KodosiTheme.inkMuted
                text: qsTr("Keep it in a safe place, such as a password manager. It approves a new device when you have no other device. Kodosi does not show it again.")
                wrapMode: Text.WordWrap
            }
            // Selection copy would bypass the sensitive clipboard formats.
            PlainLabel {
                Accessible.id: objectName
                Accessible.name: qsTr("Recovery key")
                Layout.fillWidth: true
                font.family: "monospace"
                font.pixelSize: KodosiTheme.scaled(16)
                font.weight: Font.DemiBold
                horizontalAlignment: Text.AlignHCenter
                objectName: "panel.settings.recovery-key.text"
                text: Models.Devices.newRecoveryKey
                wrapMode: Text.WrapAnywhere
            }
            KButton {
                Accessible.id: objectName
                Layout.alignment: Qt.AlignHCenter
                iconName: root.copied ? "check" : "copy"
                objectName: "panel.settings.recovery-key.copy"
                text: root.copied ? qsTr("Copied") : qsTr("Copy")

                onClicked: {
                    Models.Devices.copyNewRecoveryKey();
                    root.copied = true;
                }
            }
        }
    }
    KDialog {
        id: revoke

        property string deviceId: ""
        property string label: ""
        property bool removesRecoveryKey: false

        destructive: true
        standardButtons: Dialog.Ok | Dialog.Cancel
        title: qsTr("Remove %1?").arg(label)
        onOpened: standardButton(Dialog.Ok).text = qsTr("Remove")

        onAccepted: Models.Devices.revoke(deviceId)

        PlainLabel {
            width: 340
            color: KodosiTheme.inkMuted
            text: revoke.removesRecoveryKey ? qsTr("The recovery key stops working. You can make a new one.")
                : Models.Devices.hasRecoveryKey ? qsTr("It loses access until you approve it again. Kodosi does not undo what it already did. If it was lost or stolen, also make a new recovery key.")
                : qsTr("It loses access until you approve it again. Kodosi does not undo what it already did.")
            wrapMode: Text.WordWrap
        }
    }
}
