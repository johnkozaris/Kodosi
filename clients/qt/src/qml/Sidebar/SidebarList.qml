pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import QtQuick.Controls.Basic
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
    readonly property bool collapsed: !Models.Workbench.sidebarOpen
    readonly property bool titled: groups.some(group => !!group.computer?.deviceId)
    readonly property int firstRegular: groups[0]?.unreads ? 1 : 0
    readonly property var invitations: Models.Projects.invitations
    readonly property bool projectsFoldable: projects.length > 0 || invitations.length > 0
    readonly property bool projectsFolded: projectsFoldable && Models.Workbench.projectsCollapsed
    readonly property bool projectsUnread: projectsFolded && (invitations.length > 0 || Models.Projects.unreadProjects.length > 0)
    readonly property var projectsWaitingSession: projectsFolded && !projectsUnread
        ? Identity.sessions([].concat(...Object.values(Models.Sessions.ofProject))).find(session => session.needsYou === true) || null
        : null
    property string renamingId: ""
    property var collapsedFolders: ({})
    property var collapsedComputers: ({})
    /// Somebody chose another row, and it did not come into sight yet.
    property bool chosen: false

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
    /// Brings the chosen row into sight as soon as the list has it.
    function bringChosen(): void {
        const row = highlight.target
        if (!chosen || !row)
            return
        chosen = false
        for (let at = row.parent; at && at !== root; at = at.parent)
            (at as Column)?.forceLayout()
        positionViewAtChild(row, Flickable.Contain)
    }

    contentHeight: content.implicitHeight + 16
    clip: true
    boundsBehavior: Flickable.StopAtBounds
    ScrollBar.vertical: KScrollBar {}
    onSelectionChanged: {
        chosen = true
        Qt.callLater(bringChosen)
    }

    SidebarPill {
        id: highlight
        column: content
        visible: target !== null && !root.collapsed
        onTargetChanged: Qt.callLater(root.bringChosen)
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
            onClicked: Models.Workbench.projectsCollapsed = !Models.Workbench.projectsCollapsed
            onAddClicked: root.accountReady ? Ask.newProject() : Ask.signIn()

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
                approvalSign: root.approvalSign
                view: root

                onSelectedChanged: highlight.claim(project, selected)
                Component.onCompleted: highlight.claim(project, selected)
                Component.onDestruction: highlight.claim(project, false)

                onClicked: Models.Projects.show(entry.id)
                T.ContextMenu.onRequested: position => {
                    const menu = projectMenu.made() as SidebarProjectMenu
                    menu.projectId = project.entry.id || ""
                    menu.popupFor(project, position)
                }
            }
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
                            onClicked: Models.Workbench.page = Models.Workbench.Sessions
                        }
                    }
                    Loader {
                        width: parent.width
                        active: root.titled && folder.group.first === true
                        visible: active
                        sourceComponent: SidebarComputer {
                            id: computerHeader

                            computer: folder.computer
                            first: folder.firstComputer
                            folded: folder.computerFolded
                            sessions: folder.computerFolded ? root.computerSessions(folder.computer.id) : []
                            onClicked: root.collapsedComputers = root.toggled(root.collapsedComputers, folder.computer.id)
                            T.ContextMenu.onRequested: position => {
                                if (!computerHeader.machine)
                                    return
                                const menu = machineMenu.made() as SidebarMachineMenu
                                menu.computer = computerHeader.machine.deviceId
                                menu.popupFor(computerHeader, position)
                            }
                        }
                    }
                    Item {
                        width: 1
                        height: 6
                        visible: folder.named && !folder.computerFolded && !(root.titled && folder.group.first === true) && !folder.firstComputer
                    }
                    SidebarFolder {
                        width: parent.width
                        visible: folder.pinned || (folder.named && !folder.computerFolded)
                        group: folder.group
                        folded: folder.folded
                        movable: root.computerFolders(folder.computer.id).length > 1
                        branching: folder.named && branchPopover.directory === folder.place.directory
                        onBranchAsked: key => (branchPopover.made() as BranchPopover).openAt(key, folder.place.directory)
                        onClicked: root.collapsedFolders = root.toggled(root.collapsedFolders, folder.place.id || "pinned")
                    }
                    SidebarRows {
                        width: parent.width
                        group: folder.group
                        folded: folder.folded || folder.computerFolded
                        selection: root.selection
                        renamingId: root.renamingId
                        pill: highlight
                        view: root
                        onRenameAsked: sessionId => root.renamingId = sessionId
                        onRenameEnded: root.renamingId = ""
                        onMenuAsked: (row, sessionId, position) => {
                            const menu = sessionMenu.made() as SidebarSessionMenu
                            menu.sessionId = sessionId
                            menu.popupFor(row, position)
                        }
                    }
                }
                SidebarFolderDrop {
                    anchors.fill: parent
                    folderId: folder.place.id || ""
                    computerId: folder.computer.id || ""
                    reorderable: folder.named && !folder.computerFolded
                    onLanded: (dragged, below) => root.moveFolder(folder.computer.id, dragged, folder.place.id, below)
                }
            }
        }
    }

    Later {
        id: machineMenu
        sourceComponent: SidebarMachineMenu {}
    }
    Later {
        id: projectMenu
        sourceComponent: SidebarProjectMenu {}
    }
    Later {
        id: sessionMenu
        sourceComponent: SidebarSessionMenu {
            onRenameChosen: sessionId => root.renamingId = sessionId
        }
    }
    Later {
        id: branchPopover

        /// The folder that it opened for.
        readonly property string directory: (item as BranchPopover)?.visible ? (item as BranchPopover).directory : ""

        sourceComponent: BranchPopover {}
    }
}
