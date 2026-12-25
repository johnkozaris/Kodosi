import Kodosi 1.0
import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts
import Kodosi.Models 1.0 as Models

/// Asks whether an agent may do one thing.
ColumnLayout {
    id: root

    required property var ask
    required property Models.SessionChat chat
    required property var session
    required property Look look
    required property real room
    required property Flickable viewport
    readonly property real detailRoom: room - 22 - 24 - keys.implicitHeight - 20
        - (helperRow.visible ? helperRow.implicitHeight + 10 : 0) - (reason.visible ? reason.implicitHeight + 10 : 0)
    readonly property int lineRoom: detailRoom >= 16 * changeLine.height + 30 ? 14 : 4

    spacing: 10

    FontMetrics {
        id: changeLine

        font.family: "monospace"
        font.pixelSize: KodosiTheme.fontCaption
    }
    AskHeader {
        chat: root.chat
        session: root.session
        look: root.look
        iconName: root.ask.icon || "tools"

        Footnote {
            Layout.fillWidth: true
            text: root.ask.title || ""
            color: root.look.ink
            font.family: "monospace"
            wrapMode: Text.WrapAnywhere

            ToolTip.visible: titleHover.hovered
            ToolTip.text: root.ask.name || ""
            ToolTip.delay: Tip.delay

            HoverHandler { id: titleHover }
        }
    }
    RowLayout {
        id: helperRow

        visible: (root.ask.helper || "").length > 0
        spacing: 5

        KIcon {
            size: KodosiTheme.scaled(11)
            name: "agents"
            color: root.look.inkFaint
        }
        Caption {
            Layout.fillWidth: true
            text: root.ask.helper || ""
            color: root.look.inkFaint
        }
    }
    Footnote {
        id: reason

        Layout.fillWidth: true
        visible: text.length > 0
        text: root.ask.reason || ""
        color: root.look.inkMuted
        wraps: true
    }
    CodeWell {
        Layout.fillWidth: true
        visible: (root.ask.command || "").length > 0
        code: root.ask.command || ""
        most: root.detailRoom >= 150 ? 140 : 56
        look: root.look
    }
    ChangeLines {
        Layout.fillWidth: true
        visible: (root.ask.lines || []).length > 0
        lines: (root.ask.lines || []).slice(0, root.lineRoom)
        more: (root.ask.lines || []).length > root.lineRoom
        look: root.look
    }
    Flow {
        id: keys

        Layout.fillWidth: true
        spacing: 6

        AnswerKey {
            id: allow

            chat: root.chat
            ask: root.ask
            answer: ({ kind: "allow" })
            viewport: root.viewport
            terminalLook: root.look
            variant: KButton.Primary
            text: qsTr("Allow once")
        }
        AnswerKey {
            chat: root.chat
            ask: root.ask
            answer: ({ kind: "deny" })
            viewport: root.viewport
            terminalLook: root.look
            text: qsTr("Deny")
        }
        AnswerKey {
            id: always

            chat: root.chat
            ask: root.ask
            answer: ({ kind: "always" })
            viewport: root.viewport
            width: Math.min(implicitWidth, keys.width)
            implicitWidth: offer.implicitWidth + leftPadding + rightPadding
            implicitHeight: Math.max(allow.implicitHeight, offer.implicitHeight + 8)
            visible: (root.ask.always || "").length > 0
            terminalLook: root.look
            text: root.ask.sessionOnly ? qsTr("Allow %1 for this session").arg(root.ask.always || "")
                : qsTr("Always %1").arg(root.ask.always || "")

            contentItem: Footnote {
                id: offer

                text: always.text
                color: always.foreground
                font.family: root.ask.alwaysCode ? "monospace" : KodosiTheme.fontFamily
                font.weight: Font.DemiBold
                wraps: true
                horizontalAlignment: Text.AlignHCenter
                verticalAlignment: Text.AlignVCenter
            }
        }
    }
}
