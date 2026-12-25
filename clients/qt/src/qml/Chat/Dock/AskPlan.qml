pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts
import Kodosi.Models 1.0 as Models

/// Shows the plan of an agent and asks how it goes on.
ColumnLayout {
    id: root

    required property var ask
    required property Models.SessionChat chat
    required property var session
    required property Look look
    required property real room
    required property Flickable viewport

    signal linkActivated(string link)

    spacing: 10

    AskHeader {
        chat: root.chat
        session: root.session
        look: root.look
        iconName: "tasks"

        PlainLabel {
            Layout.fillWidth: true
            text: qsTr("Plan")
            color: root.look.ink
            font.weight: Font.DemiBold
        }
    }
    Item {
        readonly property real most: Math.min(260, Math.max(96, root.room - 130))

        Layout.fillWidth: true
        Layout.preferredHeight: Math.min(prose.implicitHeight + 24, most)
        visible: (root.ask.blocks || []).length > 0

        Rectangle {
            anchors.fill: parent
            radius: KodosiTheme.radiusMd
            color: root.look.surface
        }
        Flickable {
            anchors.fill: parent
            contentHeight: prose.implicitHeight + 24
            boundsBehavior: Flickable.StopAtBounds
            clip: true
            ScrollBar.vertical: KScrollBar {}

            AgentProse {
                id: prose

                x: 12
                y: 12
                width: parent.width - 24
                blocks: root.ask.blocks || []
                look: root.look
                onLinkActivated: link => root.linkActivated(link)
            }
        }
    }
    Flow {
        Layout.fillWidth: true
        spacing: 6

        Repeater {
            model: root.ask.choices || []

            AnswerKey {
                required property var modelData
                required property int index

                chat: root.chat
                ask: root.ask
                answer: ({ kind: "plan", choice: modelData.choice })
                viewport: root.viewport
                terminalLook: root.look
                variant: index === 0 ? KButton.Primary : KButton.Secondary
                text: modelData.label
            }
        }
        AnswerKey {
            chat: root.chat
            ask: root.ask
            answer: ({ kind: "deny" })
            viewport: root.viewport
            terminalLook: root.look
            text: qsTr("Keep planning")
        }
    }
}
