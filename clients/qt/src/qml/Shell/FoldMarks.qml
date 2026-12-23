pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import QtQuick.Layouts
import Kodosi.Models 1.0 as Models

/// What a folded part of the sidebar holds.
RowLayout {
    id: root

    property var sessions: []
    property var projects: []
    property bool unread: false
    property var waitingSession: null
    readonly property var list: sessions || []
    readonly property var keys: projects || []
    readonly property int count: list.length + keys.length
    readonly property var signed: waitingSession || list.find(entry => entry.needsYou) || list.find(entry => entry.sign) || null

    spacing: 5

    Row {
        spacing: -4

        Repeater {
            model: Math.min(root.list.length, 3)

            Rectangle {
                required property int index
                readonly property var session: root.list[index] || ({})
                readonly property bool connected: session.connectionState === "local" || session.connectionState === "connected"
                readonly property bool awake: connected && Models.DesktopState.stagedSessionIds.indexOf(session.id || "") >= 0
                readonly property color tint: Identity.accountTint(Models.Agents.kind(session.program || ""),
                    session.programAccount !== undefined ? session.programAccount : -1)

                width: 13
                height: 13
                radius: 4
                color: awake ? tint : KodosiTheme.mix(KodosiTheme.raised, tint, 0.25)
                border.width: 1.5
                border.color: KodosiTheme.ground
            }
        }
        Repeater {
            model: Math.min(root.keys.length, 3)

            Item {
                id: projectMark

                required property int index

                width: 13
                height: 13

                ProjectSigil {
                    key: root.keys[projectMark.index] || ""
                    size: 13
                }
                Rectangle {
                    anchors.fill: parent
                    radius: 4
                    color: "transparent"
                    border.width: 1.5
                    border.color: KodosiTheme.ground
                }
            }
        }
    }
    RollingText {
        visible: root.count > 3
        text: "+" + String(root.count - 3)
        color: KodosiTheme.inkFaint
        font.pixelSize: KodosiTheme.fontCaption
    }
    NewDot {
        visible: root.unread
    }
    StatusSign {
        size: 10
        session: root.unread ? null : root.signed
    }
}
