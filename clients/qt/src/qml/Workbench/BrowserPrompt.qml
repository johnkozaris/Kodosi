pragma ComponentBehavior: Bound
pragma Translator: "CanvasBrowser"

import Kodosi 1.0
import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts

FocusScope {
    id: root

    /// The question of the page: its id, kind, origin, message and text.
    required property var dialog
    // Chromium asks to leave in English.
    readonly property string message: dialog.kind === "beforeunload" ? qsTr("Leave this page? Your changes could be lost.")
        : dialog.message

    signal answered(var step)

    function reply(accept: bool): void {
        const step = { kind: "dialog", id: dialog.id, accept: accept };
        if (accept && answer.visible)
            step.text = answer.text;
        answered(step);
    }

    anchors.centerIn: parent
    width: Math.max(0, Math.min(340, parent.width - 32))
    height: Math.min(column.implicitHeight + 28, Math.max(0, parent.height - 16))
    Accessible.role: Accessible.Dialog
    Accessible.name: dialog.origin
    Accessible.description: message
    Keys.onEscapePressed: reply(dialog.kind === "alert")

    Rectangle {
        anchors.fill: parent
        radius: KodosiTheme.radiusMd
        color: KodosiTheme.lifted
    }
    ColumnLayout {
        id: column

        anchors.fill: parent
        anchors.margins: 14
        spacing: 10

        KScrollView {
            id: scroll

            focus: true
            Layout.fillWidth: true
            Layout.fillHeight: true
            Layout.preferredHeight: words.implicitHeight
            contentWidth: availableWidth
            rightPadding: 9
            clip: true
            ScrollBar.vertical.active: contentHeight > availableHeight
            ScrollBar.vertical.minimumSize: Math.min(1, 16 / Math.max(1, height))

            Column {
                id: words

                width: scroll.availableWidth
                spacing: 6
                PlainLabel {
                    width: parent.width
                    text: root.dialog.origin
                    visible: text.length > 0
                    wrapMode: Text.WrapAnywhere
                    font.weight: Font.DemiBold
                }
                PlainLabel {
                    width: parent.width
                    text: root.message
                    wraps: true
                }
            }
        }
        KTextField {
            id: answer

            Layout.fillWidth: true
            visible: root.dialog.kind === "prompt"
            text: root.dialog.text
            Accessible.name: root.message
            onAccepted: root.reply(true)
        }
        RowLayout {
            Layout.alignment: Qt.AlignRight

            KButton {
                visible: root.dialog.kind !== "alert"
                text: qsTr("Cancel")
                onClicked: root.reply(false)
            }
            KButton {
                text: qsTr("OK")
                variant: KButton.Primary
                onClicked: root.reply(true)
            }
        }
    }
}
