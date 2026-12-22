pragma Translator: "SessionTile"

import Kodosi 1.0
import QtQuick
import QtQuick.Layouts
import Kodosi.Models 1.0 as Models

/// Says in place of the terminal why it is not there, and offers what helps.
ColumnLayout {
    id: root

    signal retryRequested

    required property string absence
    required property var session
    required property var power
    required property string error
    required property Look look
    readonly property bool asleep: absence === "away" && power.away === "asleep"

    spacing: 14

    PlainLabel {
        Layout.fillWidth: true
        color: root.look.ink
        font.pixelSize: KodosiTheme.fontHeadline
        font.weight: Font.DemiBold
        horizontalAlignment: Text.AlignHCenter
        objectName: root.objectName + ".title"
        text: root.absence === "closing" ? qsTr("Closing") : root.absence === "failed" ? qsTr("This session is not available")
            : root.absence === "unreachable" ? qsTr("Offline") : root.session.trouble || ""
    }
    PlainLabel {
        Layout.fillWidth: true
        color: root.look.inkMuted
        font.pixelSize: KodosiTheme.fontFootnote
        horizontalAlignment: Text.AlignHCenter
        text: root.absence === "noAccess" ? root.session.message || "" : root.absence === "failed" ? root.error
            : root.absence === "unreachable" ? qsTr("The session opens when the connection is back.")
            : root.absence === "away" ? root.power.problem || qsTr("The session opens when its computer is back.") : ""
        visible: text.length > 0
        wrapMode: Text.WordWrap
    }
    KButton {
        Layout.alignment: Qt.AlignHCenter
        enabled: !root.asleep || root.power.canWake === true
        objectName: root.objectName + (root.absence === "noAccess" ? ".devices" : root.asleep ? ".wake" : ".retry")
        terminalLook: root.look
        text: root.absence === "noAccess" ? qsTr("Open devices") : !root.asleep ? qsTr("Try again")
            : root.power.busy === "waking" ? qsTr("Waking…") : qsTr("Wake")
        variant: root.absence === "noAccess" ? KButton.Secondary : KButton.Primary
        visible: root.absence !== "closing" && (root.absence !== "away" || root.asleep)

        onClicked: {
            if (root.absence === "noAccess")
                Models.DesktopState.showSettings(Models.DesktopState.Account)
            else if (root.asleep)
                Models.Devices.wake(root.session.hostDeviceId)
            else if (root.absence === "unreachable")
                Models.Account.retryConnection()
            else
                root.retryRequested()
        }
    }
}
