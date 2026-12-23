pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts
import QtQuick.Templates as T
import Kodosi.Models 1.0 as Models

/// The projects and sessions of the open sidebar.
Flickable {
    id: root

    required property var groups
    required property var projects
    required property string selection
    required property bool accountReady
    required property var approvalSign
    readonly property bool collapsed: !Models.DesktopState.sidebarOpen
    readonly property bool titled: groups.some(group => !!group.computer?.deviceId)
    readonly property int firstRegular: groups[0]?.unreads ? 1 : 0
    readonly property var invitations: Models.Projects.invitations
    readonly property bool projectsFoldable: projects.length > 0 || invitations.length > 0
    readonly property bool projectsFolded: projectsFoldable && Models.DesktopState.projectsCollapsed
    readonly property bool projectsUnread: projectsFolded && (invitations.length > 0 || Models.Projects.unreadProjects.length > 0)
    readonly property var projectsWaitingSession: projectsFolded && !projectsUnread
        ? Models.Sessions.sessions.find(session => !!session.projectId && session.status !== "closing" && session.needsYou === true) || null
        : null
    readonly property var projectWork: {
        if (projectsFolded)
            return ({})
        const work = {}
        for (const session of Models.Sessions.sessions) {
            if (!session.projectId)
                continue
            const project = work[session.projectId] || (work[session.projectId] = { asks: false, working: false })
            project.asks = project.asks || session.needsYou === true
            project.working = project.working || session.working === true
        }
        return work
    }
    property string renamingId: ""
    property Item pillTarget: null
    property var collapsedFolders: ({})
    property var collapsedComputers: ({})

    signal projectRequested(string id)
    signal newProjectRequested
    signal detailsRequested(string sessionId)
    signal shareRequested(string sessionId)
    signal machinesRequested(string computer)

    function landed(sessions: var, landing: var): var {
        const lifted = sessions.find(session => session.id === landing.sessionId)
        if (!lifted)
            return sessions
        const arranged = sessions.filter(session => session !== lifted)
        arranged.splice(Math.min(landing.place, arranged.length), 0, lifted)
        return arranged
    }
    function computerSessions(computer: string): var {
        return root.groups.filter(group => group.computer?.id === computer)
            .reduce((all, group) => all.concat(group.sessions), [])
    }
    /// The named folders of a computer, which the person can put in another order.
    function computerFolders(computer: string): var {
        return root.groups.filter(group => group.computer?.id === computer && !!group.folder.directory)
            .map(group => group.folder.id)
    }
    function moveFolder(computer: string, dragged: string, target: string, after: bool): void {
        const folders = root.computerFolders(computer)
        if (folders.length < 2 || dragged === target || !folders.includes(dragged) || !folders.includes(target))
            return
        const next = folders.filter(folder => folder !== dragged)
        const targetIndex = next.indexOf(target)
        next.splice(after ? targetIndex + 1 : targetIndex, 0, dragged)
        if (next.join("\n") !== folders.join("\n"))
            Models.Sessions.arrangeFolders(next)
    }
    function toggled(folds: var, key: string): var {
        const next = Object.assign({}, folds)
        next[key] = next[key] !== true
        return next
    }
    function claimPill(item: Item, selected: bool): void {
        if (selected)
            pillTarget = item
        else if (pillTarget === item)
            pillTarget = null
    }

    contentHeight: content.implicitHeight + 16
    clip: true
    boundsBehavior: Flickable.StopAtBounds
    ScrollBar.vertical: KScrollBar {}

    SelectionPill {
        x: content.x
        y: content.y + Place.within(root.pillTarget, content).y
        width: content.width
        height: root.pillTarget?.height ?? 0
        visible: !!root.pillTarget && !root.collapsed
        radius: KodosiTheme.radiusMd
        fill: KodosiTheme.raised

        Behavior on y { NumberAnimation { duration: KodosiTheme.motionSpring; easing.type: Easing.OutBack; easing.overshoot: KodosiTheme.overshoot } }
        Behavior on height { NumberAnimation { duration: KodosiTheme.motionSnappy; easing.type: Easing.OutCubic } }
    }
    Column {
        id: content
        x: 8
        y: 8
        width: root.width - 16
        spacing: 2

        SidebarSection {
            title: qsTr("Projects")
            addName: qsTr("New project")
            interactive: root.projectsFoldable
            foldable: root.projectsFoldable
            folded: root.projectsFolded
            projects: root.projects.map(entry => entry.id)
            unread: root.projectsUnread
            waitingSession: root.projectsWaitingSession
            onClicked: Models.DesktopState.projectsCollapsed = !Models.DesktopState.projectsCollapsed
            onAddClicked: root.accountReady ? root.newProjectRequested() : Models.DesktopState.signInRequested()

            Repeater {
                model: root.projectsFolded ? root.projects.length : 0

                FoldSpot {
                    required property int index
                    readonly property var entry: root.projects[index] || ({})

                    x: 10
                    y: 3
                    width: 22
                    height: 22
                    key: "project:" + (entry.id || "")
                    place: "row"
                    sigil: entry.id || ""
                    tucked: true
                }
            }
        }
        Repeater {
            model: root.projectsFolded ? 0 : root.invitations.length

            SidebarInvitation {
                required property int index

                width: content.width
                entry: root.invitations[index] || ({})
            }
        }
        Repeater {
            model: root.projectsFolded ? 0 : root.projects.length

            SidebarProject {
                id: project

                required property int index

                width: parent ? parent.width : 0
                entry: root.projects[index] || ({})
                selected: root.selection === "project:" + entry.id
                work: root.projectWork[entry.id] || ({ asks: false, working: false })
                approvalSign: root.approvalSign
                view: root

                onSelectedChanged: root.claimPill(project, selected)
                Component.onCompleted: root.claimPill(project, selected)
                Component.onDestruction: root.claimPill(project, false)

                onClicked: root.projectRequested(entry.id)
                T.ContextMenu.onRequested: position => {
                    projectMenu.projectId = project.entry.id || ""
                    projectMenu.popupFor(project, position)
                }
            }
        }
        Caption {
            width: parent.width
            leftPadding: 10
            visible: !root.projectsFolded && Models.Projects.catalogTruncated
            text: qsTr("Some projects are not shown.")
            wraps: true
        }
        Item { width: 1; height: 14 }
        Repeater {
            model: Math.max(1, root.groups.length)

            Item {
                id: folder

                required property int index
                readonly property var group: root.groups[index] || ({})
                readonly property bool unreads: group.unreads === true
                readonly property bool pinned: group.pinned === true
                /// The computer and the folder on it, for a part that belongs to one.
                readonly property var computer: group.computer || ({})
                readonly property var place: group.folder || ({})
                readonly property bool named: !!place.directory
                readonly property bool folded: (pinned || named) && root.collapsedFolders[place.id || "pinned"] === true
                readonly property bool computerFolded: root.titled && root.collapsedComputers[computer.id || ""] === true
                readonly property bool firstComputer: index === root.firstRegular

                width: content.width
                height: folderColumn.implicitHeight

                Column {
                    id: folderColumn
                    width: parent.width
                    spacing: 2

                    Item { width: 1; height: 14; visible: folder.firstComputer && folder.index > 0 }
                    Loader {
                        width: parent.width
                        active: folder.unreads || (folder.firstComputer && !root.titled)
                        visible: active
                        sourceComponent: SidebarSection {
                            title: folder.unreads ? qsTr("Unreads") : qsTr("Sessions")
                            interactive: !folder.unreads
                            onClicked: Models.DesktopState.activeView = Models.DesktopState.Sessions
                        }
                    }
                    SidebarComputer {
                        id: computerHeader

                        width: parent.width
                        visible: root.titled && folder.group.first === true
                        computer: folder.computer
                        first: folder.firstComputer
                        folded: folder.computerFolded
                        sessions: folder.computerFolded ? root.computerSessions(folder.computer.id) : []
                        onClicked: root.collapsedComputers = root.toggled(root.collapsedComputers, folder.computer.id)
                        onSettingsRequested: root.machinesRequested(machine.deviceId)
                        T.ContextMenu.onRequested: position => {
                            if (!computerHeader.machine)
                                return
                            machineMenu.computer = computerHeader.machine.deviceId
                            machineMenu.popupFor(computerHeader, position)
                        }
                    }
                    Item {
                        width: 1
                        height: 6
                        visible: folder.named && !folder.computerFolded && !(root.titled && folder.group.first === true) && !folder.firstComputer
                    }
                    KKey {
                        id: folderHeader
                        width: parent.width
                        height: 24
                        visible: folder.pinned || (folder.named && !folder.computerFolded)
                        underlined: true
                        Accessible.name: folder.computer.name ? qsTr("%1 on %2").arg(folderLabel.text, folder.computer.name) : folderLabel.text
                        contentItem: RowLayout {
                            spacing: 6
                            KIcon {
                                Layout.leftMargin: 8
                                size: KodosiTheme.scaled(12)
                                name: folder.pinned ? "pin" : "folder"
                                solid: true
                                color: KodosiTheme.inkFaint
                            }
                            Caption {
                                id: folderLabel
                                Layout.fillWidth: true
                                Layout.maximumWidth: Math.ceil(implicitWidth)
                                Layout.minimumWidth: Math.min(implicitWidth, 40)
                                text: folder.group.name || ""
                                color: folderHeader.hovered ? KodosiTheme.inkMuted : KodosiTheme.inkFaint
                                font.weight: Font.Medium
                            }
                            FoldTriangle { size: KodosiTheme.scaled(8); open: !folder.folded }
                            Item { Layout.fillWidth: true }
                            FoldMarks {
                                visible: folder.folded
                                Layout.rightMargin: 2
                                sessions: folder.group.sessions || []
                            }
                            KIconButton {
                                id: branchButton
                                size: 20
                                glyph: "branch"
                                visible: folder.computer.id === "local" && folder.place.repository === true
                                    && (folderHover.hovered || (branchPopover.visible && branchPopover.directory === folder.place.directory))
                                open: branchPopover.visible && branchPopover.directory === folder.place.directory
                                Accessible.name: qsTr("New session on a new branch in %1").arg(folder.group.name)
                                tip: branchPopover.visible ? "" : qsTr("New session on a new branch")
                                onClicked: branchPopover.openAt(branchButton, folder.place.directory)
                            }
                            KIconButton {
                                readonly property string agent: folder.place.likeAgent || ""

                                Layout.rightMargin: 2
                                size: 20
                                glyph: "add"
                                visible: folder.named && folder.computer.canStart === true && folderHover.hovered
                                Accessible.name: agent.length > 0
                                    ? qsTr("New %1 in %2").arg(Models.Agents.label(agent), folder.group.name)
                                    : qsTr("New session in %1").arg(folder.group.name)
                                onClicked: Models.SessionActions.createInFolder(folder.place.id)
                            }
                            KIconButton {
                                Layout.rightMargin: 2
                                size: 20
                                glyph: "close"
                                destructive: true
                                visible: folder.computer.away === true && folderHover.hovered
                                Accessible.name: qsTr("Close sessions")
                                onClicked: closeDialog.askOffline((folder.group.sessions || []).map(session => session.id), folder.computer.name || "")
                            }
                        }
                        HoverHandler { id: folderHover }
                        Item {
                            anchors.fill: parent
                            z: -1
                            Drag.dragType: Drag.Automatic
                            Drag.supportedActions: Qt.MoveAction
                            Drag.mimeData: ({
                                "application/x-kodosi-sidebar-folder": folder.place.id || "",
                                "application/x-kodosi-sidebar-folder-computer": folder.computer.id || ""
                            })
                            Drag.active: folderDrag.active

                            DragHandler {
                                id: folderDrag
                                enabled: folder.named && root.computerFolders(folder.computer.id).length > 1
                                target: null
                            }
                        }
                        onClicked: root.collapsedFolders = root.toggled(root.collapsedFolders, folder.place.id || "pinned")
                    }
                    DropArea {
                        id: rows

                        property var moving: null
                        property bool settling: false
                        readonly property bool shuffling: moving !== null || settling
                        readonly property var sessions: folder.group.sessions || []
                        readonly property var shown: moving ? root.landed(sessions, moving) : sessions

                        function place(y: real): int {
                            return Math.max(0, Math.min(Math.floor(y / (rows.height + rowColumn.spacing) * rows.sessions.length), rows.sessions.length - 1))
                        }
                        function dragged(drag: var): string {
                            if (folder.unreads)
                                return ""
                            const sessionId = drag.getDataAsString("application/x-kodosi-sidebar-session")
                            return rows.sessions.length > 1 && rows.sessions.some(session => session.id === sessionId) ? sessionId : ""
                        }
                        function settle(): void {
                            rows.settling = true
                            rows.moving = null
                            Qt.callLater(() => {
                                rows.settling = false
                            })
                        }

                        width: parent.width
                        height: rowColumn.height
                        visible: rowRepeater.count > 0
                        keys: ["application/x-kodosi-sidebar-session"]
                        onEntered: drag => {
                            const sessionId = rows.dragged(drag)
                            drag.accepted = sessionId.length > 0
                            if (drag.accepted)
                                rows.moving = { sessionId, place: rows.place(drag.y) }
                        }
                        onPositionChanged: drag => {
                            const place = rows.place(drag.y)
                            if (rows.moving && rows.moving.place !== place)
                                rows.moving = { sessionId: rows.moving.sessionId, place }
                        }
                        onExited: rows.settle()
                        onDropped: drop => {
                            const sessionId = rows.dragged(drop)
                            const ids = sessionId.length > 0
                                ? root.landed(rows.sessions, { sessionId, place: rows.place(drop.y) }).map(session => session.id)
                                : []
                            if (ids.length > 0)
                                drop.accept(Qt.MoveAction)
                            if (ids.length > 0 && ids.join() !== rows.sessions.map(session => session.id).join()) {
                                const focused = Array.from({ length: rowRepeater.count }, (_, at) => rowRepeater.itemAt(at)).find(row => row && row.activeFocus)?.sessionId
                                if (folder.pinned)
                                    Models.DesktopState.arrangePins(ids)
                                else
                                    Models.Sessions.arrange(folder.place.id, ids)
                                if (focused)
                                    Qt.callLater(() => rowRepeater.itemAt(rows.shown.findIndex(session => session.id === focused))?.forceActiveFocus())
                            }
                            rows.settle()
                        }

                        Column {
                            id: rowColumn

                            width: parent.width
                            spacing: 2

                            Repeater {
                                id: rowRepeater

                                model: folder.folded || folder.computerFolded ? 0 : rows.sessions.length

                                SidebarSession {
                                    id: row

                                    required property int index
                                    readonly property bool holdsPill: selected && !lifted

                                    width: parent ? parent.width : 0
                                    session: rows.shown[index] || ({})
                                    selected: root.selection === "terminal:" + sessionId
                                    sharedBy: (folder.unreads || folder.pinned) && session.isOwner === false && !!session.ownerName
                                    renaming: root.renamingId === sessionId && sessionId.length > 0
                                    lifted: rows.moving !== null && rows.moving.sessionId === sessionId
                                    instant: rows.shuffling
                                    view: root

                                    onHoldsPillChanged: root.claimPill(row, holdsPill)
                                    Component.onCompleted: root.claimPill(row, holdsPill)
                                    Component.onDestruction: root.claimPill(row, false)

                                    onClicked: Models.SessionActions.activate(sessionId)
                                    onDoubleClicked: {
                                        if (session.isOwner === true)
                                            root.renamingId = sessionId
                                    }
                                    onRenameEnded: root.renamingId = ""
                                    onCloseRequested: closeDialog.ask(sessionId, session.name || "")
                                    T.ContextMenu.onRequested: position => {
                                        terminalMenu.sessionId = row.sessionId
                                        terminalMenu.popupFor(row, position)
                                    }
                                }
                            }
                        }
                    }
                }
                DropArea {
                    id: folderDrop

                    property bool dropAfter: false
                    readonly property bool reorderable: folder.named && !folder.computerFolded

                    function accepts(drag: var): bool {
                        if (!reorderable)
                            return false
                        const draggedKey = drag.getDataAsString("application/x-kodosi-sidebar-folder")
                        const draggedComputer = drag.getDataAsString("application/x-kodosi-sidebar-folder-computer")
                        return draggedKey.length > 0 && draggedKey !== folder.place.id && draggedComputer === folder.computer.id
                    }

                    anchors.fill: parent
                    keys: ["application/x-kodosi-sidebar-folder"]
                    onEntered: drag => {
                        drag.accepted = accepts(drag)
                        if (drag.accepted)
                            dropAfter = drag.y >= height / 2
                    }
                    onPositionChanged: drag => {
                        if (containsDrag)
                            dropAfter = drag.y >= height / 2
                    }
                    onDropped: drop => {
                        if (!accepts(drop))
                            return
                        drop.accept(Qt.MoveAction)
                        root.moveFolder(folder.computer.id, drop.getDataAsString("application/x-kodosi-sidebar-folder"),
                            folder.place.id, drop.y >= height / 2)
                    }

                    Rectangle {
                        visible: folderDrop.containsDrag && !folderDrop.dropAfter
                        anchors.top: parent.top
                        anchors.left: parent.left
                        anchors.right: parent.right
                        anchors.leftMargin: 6
                        anchors.rightMargin: 6
                        height: 2
                        radius: 1
                        color: KodosiTheme.accent
                    }
                    Rectangle {
                        visible: folderDrop.containsDrag && folderDrop.dropAfter
                        anchors.bottom: parent.bottom
                        anchors.left: parent.left
                        anchors.right: parent.right
                        anchors.leftMargin: 6
                        anchors.rightMargin: 6
                        height: 2
                        radius: 1
                        color: KodosiTheme.accent
                    }
                }
            }
        }
    }

    component UnreadMenuItem: KMenuItem {
        id: unreadItem

        property bool unread: false

        text: unreadItem.unread ? qsTr("Mark as read") : qsTr("Mark as unread")
        iconName: unreadItem.unread ? "answered" : "app-badge"
    }

    KMenu {
        id: machineMenu

        property string computer: ""

        KMenuItem { text: qsTr("Machine settings"); iconName: "machines"; onTriggered: root.machinesRequested(machineMenu.computer) }
    }
    KMenu {
        id: projectMenu

        property string projectId: ""

        UnreadMenuItem {
            unread: Models.Projects.unreadProjects.indexOf(projectMenu.projectId) >= 0
            onTriggered: Models.Projects.markUnread(projectMenu.projectId, !unread)
        }
    }
    KMenu {
        id: terminalMenu

        property string sessionId: ""
        readonly property var session: Models.Sessions.presentationForSession(sessionId)

        KMenuItem { text: qsTr("Open"); iconName: "terminal"; onTriggered: Models.SessionActions.activate(terminalMenu.sessionId) }
        KMenuItem {
            text: Models.DesktopState.pinnedSessionIds.indexOf(terminalMenu.sessionId) >= 0 ? qsTr("Unpin") : qsTr("Pin")
            iconName: "pin"
            onTriggered: Models.DesktopState.togglePin(terminalMenu.sessionId)
        }
        UnreadMenuItem {
            unread: Models.Sessions.unseen.indexOf(terminalMenu.sessionId) >= 0
            onTriggered: Models.SessionActions.markUnread(terminalMenu.sessionId, !unread)
        }
        KMenuItem { text: qsTr("Rename"); iconName: "edit"; enabled: terminalMenu.session.isOwner === true; onTriggered: root.renamingId = terminalMenu.sessionId }
        KMenuItem { text: qsTr("Share…"); iconName: "share"; enabled: terminalMenu.session.isOwner === true; onTriggered: root.shareRequested(terminalMenu.sessionId) }
        KMenuItem { text: qsTr("Details"); iconName: "info"; onTriggered: root.detailsRequested(terminalMenu.sessionId) }
        KMenuSeparator {}
        KMenuItem { text: qsTr("Minimize"); iconName: "minimize"; enabled: Models.DesktopState.stagedSessionIds.indexOf(terminalMenu.sessionId) >= 0; onTriggered: Models.SessionActions.minimize(terminalMenu.sessionId) }
        KMenuItem { text: qsTr("Close…"); iconName: "close"; destructive: true; enabled: terminalMenu.session.canClose === true; onTriggered: closeDialog.ask(terminalMenu.sessionId, terminalMenu.session.name || "") }
    }
    BranchPopover {
        id: branchPopover
    }
    CloseSessionDialog {
        id: closeDialog
    }
}
