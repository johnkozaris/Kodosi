pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts
import Kodosi.Models 1.0 as Models

KPopover {
    id: confirm

    readonly property string actionText: qsTr("New chat")
    readonly property bool available: !Models.Dosi.empty && (Models.Dosi.busy || Models.Dosi.state === "idle")

    x: parent.width - width
    y: parent.height + 8
    width: 280
    padding: 14
    focus: true
    transformOrigin: Popup.TopRight
    objectName: "dosi.new.confirm"
    onOpened: cancel.forceActiveFocus(Qt.PopupFocusReason)
    onAvailableChanged: if (!available) close()

    contentItem: ColumnLayout {
        spacing: 10
        Keys.onReturnPressed: confirm.close()
        Keys.onEnterPressed: confirm.close()

        PlainLabel {
            text: qsTr("Start a new chat?")
            font.pixelSize: KodosiTheme.fontHeadline
            font.weight: Font.DemiBold
        }
        PlainLabel {
            Layout.fillWidth: true
            text: qsTr("Dosi forgets this chat, here and on your other computers.")
            color: KodosiTheme.inkMuted
            font.pixelSize: KodosiTheme.fontFootnote
            wrapMode: Text.WordWrap
        }
        RowLayout {
            spacing: 6

            Item { Layout.fillWidth: true }
            KButton {
                id: cancel
                compact: true
                text: qsTr("Cancel")
                objectName: "dosi.new.cancel"
                Accessible.id: objectName
                onClicked: confirm.close()
            }
            KButton {
                compact: true
                variant: KButton.Danger
                text: qsTr("Start new chat")
                enabled: confirm.available
                objectName: "dosi.new.start"
                Accessible.id: objectName
                onClicked: {
                    confirm.close()
                    Models.Dosi.renew()
                }
            }
        }
    }
}
