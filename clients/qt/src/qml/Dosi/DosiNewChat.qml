pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts
import Kodosi.Models 1.0 as Models

/// Asks before Dosi forgets the chat.
KPopover {
    id: confirm

    readonly property bool available: !Models.Dosi.empty

    width: 280
    padding: 14
    focus: true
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
        Footnote {
            text: qsTr("Dosi forgets this chat, here and on your other computers.")
            wraps: true
        }
        RowLayout {
            spacing: 6

            Item { Layout.fillWidth: true }
            KButton {
                id: cancel
                compact: true
                text: qsTr("Cancel")
                onClicked: confirm.close()
            }
            KButton {
                compact: true
                variant: KButton.Danger
                text: qsTr("Start new chat")
                enabled: confirm.available
                onClicked: {
                    confirm.close()
                    Models.Dosi.renew()
                }
            }
        }
    }
}
