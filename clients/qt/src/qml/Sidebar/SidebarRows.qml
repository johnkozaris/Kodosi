pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import QtQuick.Templates as T
import Kodosi.Models 1.0 as Models

/// The sessions of a folder in the sidebar. The person can drag one to another place in it.
DropArea {
    id: root

    required property var group
    required property bool folded
    required property string selection
    required property string renamingId
    required property SidebarPill pill
    required property Flickable view
    /// The row that moves and the place that it has now.
    property var moving: null
    property bool settling: false
    readonly property bool unreads: group.unreads === true
    readonly property bool pinned: group.pinned === true
    readonly property var sessions: group.sessions || []
    readonly property var shown: moving ? landed(moving) : sessions

    signal renameAsked(sessionId: string)
    signal renameEnded
    signal menuAsked(row: Item, sessionId: string, position: point)

    function landed(landing: var): var {
        const arranged = root.sessions.filter(id => id !== landing.sessionId)
        if (arranged.length === root.sessions.length)
            return root.sessions
        arranged.splice(Math.min(landing.place, arranged.length), 0, landing.sessionId)
        return arranged
    }
    function place(y: real): int {
        return Math.max(0, Math.min(Math.floor(y / (root.height + rows.spacing) * root.sessions.length), root.sessions.length - 1))
    }
    function dragged(drag: var): string {
        const sessionId = drag.getDataAsString("application/x-kodosi-sidebar-session")
        return !root.unreads && root.sessions.length > 1 && root.sessions.includes(sessionId) ? sessionId : ""
    }
    function arrange(ids: var): void {
        const focused = Array.from({ length: repeater.count }, (_, at) => repeater.itemAt(at)).find(row => row && row.activeFocus)?.sessionId
        if (root.pinned)
            Models.Stage.arrangePins(ids)
        else
            Models.Sessions.arrange(root.group.folder.id, ids)
        if (focused)
            Qt.callLater(() => repeater.itemAt(root.shown.indexOf(focused))?.forceActiveFocus())
    }
    function settle(): void {
        root.settling = true
        root.moving = null
        Qt.callLater(() => {
            root.settling = false
        })
    }

    height: rows.height
    visible: repeater.count > 0
    keys: ["application/x-kodosi-sidebar-session"]
    onEntered: drag => {
        const sessionId = root.dragged(drag)
        drag.accepted = sessionId.length > 0
        if (drag.accepted)
            root.moving = { sessionId, place: root.place(drag.y) }
    }
    onPositionChanged: drag => {
        const place = root.place(drag.y)
        if (root.moving && root.moving.place !== place)
            root.moving = { sessionId: root.moving.sessionId, place }
    }
    onExited: root.settle()
    onDropped: drop => {
        const sessionId = root.dragged(drop)
        if (sessionId.length > 0) {
            const ids = root.landed({ sessionId, place: root.place(drop.y) })
            drop.accept(Qt.MoveAction)
            if (ids.join() !== root.sessions.join())
                root.arrange(ids)
        }
        root.settle()
    }

    Column {
        id: rows

        width: parent.width
        spacing: 2

        Repeater {
            id: repeater

            model: root.folded ? 0 : root.sessions.length

            SidebarSession {
                id: row

                required property int index
                readonly property bool holdsPill: selected && !lifted

                width: parent ? parent.width : 0
                sessionId: root.shown[index] ?? ""
                selected: root.selection === "terminal:" + sessionId
                sharedBy: (root.unreads || root.pinned) && session.isOwner === false && !!session.ownerName
                renaming: root.renamingId === sessionId && sessionId.length > 0
                lifted: root.moving !== null && root.moving.sessionId === sessionId
                instant: root.moving !== null || root.settling
                view: root.view

                onHoldsPillChanged: root.pill.claim(row, holdsPill)
                Component.onCompleted: root.pill.claim(row, holdsPill)
                Component.onDestruction: root.pill?.claim(row, false)

                onClicked: Models.SessionOpener.activate(sessionId)
                onDoubleClicked: {
                    if (session.isOwner === true)
                        root.renameAsked(sessionId)
                }
                onRenameEnded: root.renameEnded()
                T.ContextMenu.onRequested: position => root.menuAsked(row, sessionId, position)
            }
        }
    }
}
