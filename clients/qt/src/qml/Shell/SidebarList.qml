pragma ComponentBehavior: Bound
pragma Translator: "Sidebar"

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
    readonly property bool titled: groups.some(group => !group.unreads && !group.pinned && group.computer !== "local")
    readonly property int firstRegular: groups[0]?.unreads ? 1 : 0
    readonly property var invitations: Models.Projects.invitations
    readonly property bool projectsFoldable: projects.length > 0 || invitations.length > 0
    readonly property bool projectsFolded: projectsFoldable && Models.DesktopState.projectsCollapsed
    readonly property bool projectsUnread: projectsFolded && (invitations.length > 0 || Models.Projects.unreadProjects.length > 0)
    readonly property var projectsWaitingSession: projectsFolded && !projectsUnread
        ? Models.Sessions.sessions.find(session => !!session.projectId && session.status !== "closing" && session.asks === true) || null
        : null
    readonly property var projectWork: {
        if (projectsFolded)
            return ({})
        const work = {}
        for (const session of Models.Sessions.sessions) {
            if (!session.projectId)
                continue
            const project = work[session.projectId] || (work[session.projectId] = { asks: false, working: false })
            project.asks = project.asks || session.asks === true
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
        return root.groups.filter(group => !group.pinned && group.computer === computer)
            .reduce((all, group) => all.concat(group.sessions || []), [])
    }
    function computerFolderKeys(computer: string): var {
        return root.groups.filter(group => !group.pinned && group.folder === true && group.computer === computer)
            .map(group => group.key)
    }
    function moveFolder(computer: string, draggedKey: string, targetKey: string, after: bool): void {
        const keys = root.computerFolderKeys(computer)
        if (keys.length < 2 || draggedKey === targetKey || keys.indexOf(draggedKey) < 0 || keys.indexOf(targetKey) < 0)
            return
        const next = keys.filter(key => key !== draggedKey)
        const targetIndex = next.indexOf(targetKey)
        next.splice(after ? targetIndex + 1 : targetIndex, 0, draggedKey)
        if (next.join("\n") !== keys.join("\n"))
            Models.DesktopState.arrangeFolders(next)
    }
    function toggled(folds: var, key: string): var {
        const next = Object.assign({}, folds)
        next[key] = next[key] !== true
        return next
    }
    function syncPill(): void {
        if (!pillTarget || collapsed) {
            pill.visible = false
            return
        }
        const origin = pillTarget.mapToItem(content, 0, 0)
        pill.x = content.x + origin.x
        pill.y = content.y + origin.y
        pill.width = pillTarget.width
        pill.height = pillTarget.height
        pill.visible = true
    }
    function claimPill(item: Item, selected: bool): void {
        if (selected)
            pillTarget = item
        else if (pillTarget === item)
            pillTarget = null
    }

    onPillTargetChanged: Qt.callLater(syncPill)
    onGroupsChanged: Qt.callLater(syncPill)
    onProjectsChanged: Qt.callLater(syncPill)
    onProjectsFoldedChanged: Qt.callLater(syncPill)
    onInvitationsChanged: Qt.callLater(syncPill)
    onCollapsedChanged: Qt.callLater(syncPill)

    contentHeight: content.implicitHeight + 16
    clip: true
    boundsBehavior: Flickable.StopAtBounds
    ScrollBar.vertical: KScrollBar {}

    SelectionPill {
        id: pill
        visible: false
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

        onImplicitHeightChanged: Qt.callLater(root.syncPill)
        onWidthChanged: Qt.callLater(root.syncPill)

        SidebarSection {
            title: qsTr("Projects")
            addName: qsTr("New project")
            identifier: "sidebar.projects"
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
        PlainLabel {
            width: parent.width
            leftPadding: 10
            visible: !root.projectsFolded && Models.Projects.catalogTruncated
            text: qsTr("Some projects are not shown.")
            color: KodosiTheme.inkFaint
            font.pixelSize: KodosiTheme.fontCaption
            wrapMode: Text.WordWrap
        }
        Item { width: 1; height: 14 }
        Repeater {
            model: Math.max(1, root.groups.length)

            Item {
                id: folder

                required property int index
                readonly property var group: root.groups[index] || ({})
                readonly property bool unreads: group.unreads === true
                readonly property bool folded: group.folder === true && root.collapsedFolders[group.key] === true
                readonly property bool computerFolded: root.titled && !unreads && !group.pinned && root.collapsedComputers[group.computer] === true
                readonly property bool firstComputer: index === root.firstRegular

                width: content.width
                height: folderColumn.implicitHeight
                onYChanged: Qt.callLater(root.syncPill)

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
                            identifier: folder.unreads ? "sidebar.unreads" : "sidebar.terminals"
                            interactive: !folder.unreads
                            onClicked: Models.DesktopState.activeView = Models.DesktopState.Sessions
                        }
                    }
                    SidebarComputer {
                        id: computer

                        width: parent.width
                        visible: root.titled && folder.group.computerStart === true && !folder.group.pinned
                        group: folder.group
                        first: folder.firstComputer
                        folded: folder.computerFolded
                        sessions: folder.computerFolded ? root.computerSessions(folder.group.computer) : []
                        onClicked: root.collapsedComputers = root.toggled(root.collapsedComputers, folder.group.computer)
                        onSettingsRequested: root.machinesRequested(machine.deviceId)
                        T.ContextMenu.onRequested: position => {
                            if (!computer.machine)
                                return
                            machineMenu.computer = computer.machine.deviceId
                            machineMenu.popupFor(computer, position)
                        }
                    }
                    Item {
                        width: 1
                        height: 6
                        visible: folder.group.folder === true && !folder.computerFolded && !folder.group.pinned && !(root.titled && folder.group.computerStart === true) && !folder.firstComputer
                    }
                    KKey {
                        id: folderHeader
                        width: parent.width
                        height: 24
                        visible: folder.group.folder === true && !folder.computerFolded
                        underlined: true
                        objectName: "sidebar.folder." + folder.group.key
                        Accessible.name: folder.group.host ? qsTr("%1 on %2").arg(folderLabel.text, folder.group.host) : folderLabel.text
                        contentItem: RowLayout {
                            spacing: 6
                            KIcon {
                                Layout.leftMargin: 8
                                size: KodosiTheme.scaled(12)
                                name: folder.group.pinned ? "pin" : "folder"
                                solid: true
                                color: KodosiTheme.inkFaint
                            }
                            PlainLabel {
                                id: folderLabel
                                Layout.fillWidth: true
                                Layout.maximumWidth: Math.ceil(implicitWidth)
                                Layout.minimumWidth: Math.min(implicitWidth, 40)
                                text: folder.group.name || ""
                                color: folderHeader.hovered ? KodosiTheme.inkMuted : KodosiTheme.inkFaint
                                font.pixelSize: KodosiTheme.fontCaption
                                font.weight: Font.Medium
                                elide: Text.ElideRight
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
                                visible: folder.group.repository === true
                                    && (folderHover.hovered || (branchPopover.visible && branchPopover.directory === folder.group.directory))
                                open: branchPopover.visible && branchPopover.directory === folder.group.directory
                                objectName: "sidebar.folder.branch." + folder.group.key
                                Accessible.name: qsTr("New session on a new branch in %1").arg(folder.group.name)
                                tip: branchPopover.visible ? "" : qsTr("New session on a new branch")
                                onClicked: branchPopover.openAt(branchButton, folder.group.directory)
                            }
                            KIconButton {
                                readonly property string agent: folder.group.likeAgent || ""

                                Layout.rightMargin: 2
                                size: 20
                                glyph: "add"
                                visible: folder.group.canStart === true && folderHover.hovered
                                objectName: "sidebar.folder.new." + folder.group.key
                                Accessible.name: agent.length > 0
                                    ? qsTr("New %1 in %2").arg(Models.DesktopSettings.agentLabel(agent), folder.group.name)
                                    : qsTr("New session in %1").arg(folder.group.name)
                                onClicked: Models.SessionActions.createInFolder(folder.group.key)
                            }
                            KIconButton {
                                Layout.rightMargin: 2
                                size: 20
                                glyph: "close"
                                destructive: true
                                visible: folder.group.offline === true && folderHover.hovered
                                objectName: "sidebar.folder.close." + folder.group.key
                                Accessible.name: qsTr("Close sessions")
                                onClicked: closeDialog.askOffline((folder.group.sessions || []).map(session => session.id), folder.group.host || "")
                            }
                        }
                        HoverHandler { id: folderHover }
                        Item {
                            anchors.fill: parent
                            z: -1
                            Drag.dragType: Drag.Automatic
                            Drag.supportedActions: Qt.MoveAction
                            Drag.mimeData: ({
                                "application/x-kodosi-sidebar-folder": folder.group.key || "",
                                "application/x-kodosi-sidebar-folder-computer": folder.group.computer || ""
                            })
                            Drag.active: folderDrag.active

                            DragHandler {
                                id: folderDrag
                                enabled: folder.group.folder === true && !folder.group.pinned
                                    && root.computerFolderKeys(folder.group.computer || "").length > 1
                                target: null
                            }
                        }
                        onClicked: root.collapsedFolders = root.toggled(root.collapsedFolders, folder.group.key)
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
                        onYChanged: Qt.callLater(root.syncPill)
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
                                if (folder.group.pinned)
                                    Models.DesktopState.arrangePins(ids)
                                else
                                    Models.SessionActions.arrange(ids)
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
                                    sharedBy: (folder.unreads || folder.group.pinned === true) && session.isOwner === false && !!session.ownerName
                                    renaming: root.renamingId === sessionId && sessionId.length > 0
                                    lifted: rows.moving !== null && rows.moving.sessionId === sessionId
                                    instant: rows.shuffling
                                    view: root

                                    onHoldsPillChanged: root.claimPill(row, holdsPill)
                                    Component.onCompleted: root.claimPill(row, holdsPill)
                                    Component.onDestruction: root.claimPill(row, false)
                                    onYChanged: Qt.callLater(root.syncPill)
                                    onHeightChanged: Qt.callLater(root.syncPill)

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
                    readonly property bool reorderable: folder.group.folder === true && !folder.group.pinned && !folder.computerFolded

                    function accepts(drag: var): bool {
                        if (!reorderable)
                            return false
                        const draggedKey = drag.getDataAsString("application/x-kodosi-sidebar-folder")
                        const draggedComputer = drag.getDataAsString("application/x-kodosi-sidebar-folder-computer")
                        return draggedKey.length > 0 && draggedKey !== folder.group.key && draggedComputer === (folder.group.computer || "")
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
                        root.moveFolder(folder.group.computer || "",
                            drop.getDataAsString("application/x-kodosi-sidebar-folder"),
                            folder.group.key || "", drop.y >= height / 2)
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
            objectName: "sidebar.project.unread"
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
            objectName: "sidebar.terminal.pin"
            onTriggered: Models.DesktopState.togglePin(terminalMenu.sessionId)
        }
        UnreadMenuItem {
            unread: Models.Sessions.unseen.indexOf(terminalMenu.sessionId) >= 0
            objectName: "sidebar.terminal.unread"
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
