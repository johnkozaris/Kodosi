pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import QtQuick.Layouts
import Kodosi.Models 1.0 as Models

/// The head of a folder in the sidebar, or of the pinned sessions. The person can drag a folder to another place.
KKey {
    id: root

    required property var group
    required property bool folded
    required property bool movable
    /// The page for a new branch is open for this folder.
    required property bool branching
    readonly property bool pinned: group.pinned === true
    readonly property var computer: group.computer || ({})
    readonly property var place: group.folder || ({})
    readonly property bool named: !!place.directory

    signal branchAsked(key: Item)

    height: 24
    underlined: true
    Accessible.name: computer.name ? qsTr("%1 on %2").arg(title.text, computer.name) : title.text

    contentItem: RowLayout {
        spacing: 6

        KIcon {
            Layout.leftMargin: 8
            size: KodosiTheme.scaled(12)
            name: root.pinned ? "pin" : "folder"
            solid: true
            color: KodosiTheme.inkFaint
        }
        Caption {
            id: title
            Layout.fillWidth: true
            Layout.maximumWidth: Math.ceil(implicitWidth)
            Layout.minimumWidth: Math.min(implicitWidth, 40)
            text: root.group.name || ""
            color: root.hovered ? KodosiTheme.inkMuted : KodosiTheme.inkFaint
            font.weight: Font.Medium
        }
        FoldTriangle { size: KodosiTheme.scaled(8); open: !root.folded }
        Item { Layout.fillWidth: true }
        Loader {
            Layout.rightMargin: 2
            active: root.folded
            visible: active
            sourceComponent: FoldMarks { sessions: root.group.sessions || [] }
        }
        Loader {
            active: root.computer.id === "local" && root.place.repository === true && (hover.hovered || root.branching)
            visible: active
            sourceComponent: KIconButton {
                id: branchKey
                size: 20
                glyph: "branch"
                open: root.branching
                Accessible.name: qsTr("New session on a new branch in %1").arg(root.group.name)
                tip: open ? "" : qsTr("New session on a new branch")
                onClicked: root.branchAsked(branchKey)
            }
        }
        Loader {
            Layout.rightMargin: 2
            active: root.named && root.computer.canStart === true && hover.hovered
            visible: active
            sourceComponent: KIconButton {
                readonly property string agent: Models.Sessions.of(root.place.like || "").fields.program || ""

                size: 20
                glyph: "add"
                Accessible.name: agent.length > 0
                    ? qsTr("New %1 in %2").arg(Models.Agents.label(agent), root.group.name)
                    : qsTr("New session in %1").arg(root.group.name)
                onClicked: Models.SessionActions.createInFolder(root.place.id)
            }
        }
        Loader {
            Layout.rightMargin: 2
            active: root.computer.away === true && hover.hovered
            visible: active
            sourceComponent: KIconButton {
                size: 20
                glyph: "close"
                destructive: true
                Accessible.name: qsTr("Close sessions")
                onClicked: Ask.close(root.group.sessions || [])
            }
        }
    }
    HoverHandler { id: hover }
    Item {
        anchors.fill: parent
        z: -1
        Drag.dragType: Drag.Automatic
        Drag.supportedActions: Qt.MoveAction
        Drag.mimeData: ({
            "application/x-kodosi-sidebar-folder": root.place.id || "",
            "application/x-kodosi-sidebar-folder-computer": root.computer.id || ""
        })
        Drag.active: drag.active

        DragHandler {
            id: drag
            enabled: root.named && root.movable
            target: null
        }
    }
}
