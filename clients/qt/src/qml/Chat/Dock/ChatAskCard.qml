pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import QtQuick.Controls.Basic
import Kodosi.Models 1.0 as Models

/// What an agent asks: whether it may do something, a few questions, or whether its plan is right.
Item {
    id: root

    required property var ask
    required property Models.SessionChat chat
    required property var session
    required property Look look
    property real room: 600

    signal linkActivated(string link)
    signal terminalRequested()

    implicitHeight: Math.min(content.implicitHeight + 22, Math.max(76, room))
    Accessible.role: Accessible.Grouping
    Accessible.name: ask.kind === "terminal" ? qsTr("Answer in terminal") : ask.kind === "permission" ? ask.title || "" : ask.kind === "plan" ? qsTr("Plan") : ask.topics || ""

    Raised {
        anchors.fill: parent
        radius: KodosiTheme.radiusLg
        look: root.look
        fill: root.look.raised
        elevation: 2
    }
    Flickable {
        id: page

        x: 12
        y: 11
        width: Math.max(0, parent.width - 24)
        height: Math.max(0, parent.height - 22)
        contentHeight: content.implicitHeight
        contentWidth: width
        interactive: contentHeight > height
        clip: true
        boundsBehavior: Flickable.StopAtBounds
        ScrollBar.vertical: KScrollBar {}

        Loader {
            id: content

            width: page.width
            sourceComponent: root.ask.kind === "terminal" ? terminal : root.ask.kind === "permission" ? permission
                : root.ask.kind === "question" ? questions : plan
        }
    }

    Component {
        id: terminal

        KButton {
            text: qsTr("Answer in terminal")
            terminalLook: root.look
            variant: KButton.Primary
            compact: true
            onClicked: root.terminalRequested()
        }
    }
    Component {
        id: permission

        AskPermission {
            ask: root.ask
            chat: root.chat
            session: root.session
            look: root.look
            room: root.room
            viewport: page
        }
    }
    Component {
        id: questions

        AskQuestions {
            ask: root.ask
            chat: root.chat
            session: root.session
            look: root.look
            room: root.room
            viewport: page
        }
    }
    Component {
        id: plan

        AskPlan {
            ask: root.ask
            chat: root.chat
            session: root.session
            look: root.look
            room: root.room
            viewport: page
            onLinkActivated: link => root.linkActivated(link)
        }
    }
}
