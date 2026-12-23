pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts
import Kodosi.Models 1.0 as Models

/// Starts an agent or a terminal: the window that will open, with every choice as a key in its first line.
ColumnLayout {
    id: root

    property bool centered: false
    property bool inSheet: false
    readonly property Look look: KodosiTheme.terminalLook
    property string projectId: ""
    property string launchRequest: ""
    readonly property font commandFont: Qt.font({ family: "monospace", pixelSize: KodosiTheme.fontBody, weight: Font.Medium })
    readonly property var menus: [where.menu, folderKey.menu, accountKey.menu, modelKey.menu, modesKey.menu, projectKey.menu]

    readonly property var computers: Models.Devices.computers
    readonly property Models.LaunchDraft draft: Models.SessionActions.draft
    readonly property string computer: draft.computer
        ?? (computers.some(entry => entry.deviceId === Models.DesktopSettings.lastComputer) ? Models.DesktopSettings.lastComputer : "")
    readonly property bool available: !computer || (Models.Account.online && computers.some(entry => entry.deviceId === computer))
    readonly property string computerName: computer
        ? Models.Devices.devices.find(entry => entry.deviceId === computer)?.label || computer.slice(0, 8)
        : qsTr("This computer")
    readonly property var launcher: Models.Launcher.of(computer)
    readonly property string directory: draft.folders[computer]
        ?? (computer ? launcher.places.recent?.[0] ?? "" : Models.DesktopSettings.workingDirectory)
    readonly property bool installs: chosen.info !== null && !chosen.installed
    readonly property bool ready: available && (!chosen.info ? chosen.agent.length === 0 : installs ? !!chosen.info.install : !!chosen.plan?.start)
    readonly property var projects: Models.Projects.projects
    readonly property string projectName: projectId ? projects.find(project => project.id === projectId)?.name || qsTr("Project unavailable")
        : qsTr("No project")
    readonly property string userId: Models.Account.userId

    signal closeRequested
    signal resumeRequested
    signal started

    AgentChoice {
        id: chosen

        launcher: root.launcher
        agent: root.launcher.choice.agent || ""
        onAgentChanged: root.closeMenus()
        onInfoChanged: launcher.loadModels(agent)
    }

    /// Gives the prompt the keyboard while this launcher is what the person is at: shown, and not under a sheet.
    function focusPrompt(): void {
        if (visible && (inSheet || !Models.DesktopState.modalOpen))
            promptInput.forceActiveFocus()
    }
    /// The prompt gets the keys back, unless another menu opened instead.
    function menuClosed(): void {
        if (!menus.some(menu => menu.visible))
            focusPrompt()
    }
    function closeMenus(): void {
        for (const menu of menus ?? [])
            menu.close()
    }
    function showDraft(): void {
        const prompt = promptInput.command ? draft.command : draft.prompt
        if (promptInput.text !== prompt) {
            promptInput.text = prompt
            promptInput.cursorPosition = promptInput.length
        }
    }
    function start(): void {
        if (!ready || Models.SessionActions.busy)
            return
        launchRequest = Models.SessionActions.launch(computer, directory, projectId, chosen.installed ? chosen.plan.start : ({}),
            installs ? chosen.info.install : "")
    }
    function refresh(): void {
        if (!available)
            return
        launcher.listFolders()
        launcher.refresh(false)
        if (visible)
            launcher.refreshUsage()
    }

    spacing: centered ? 24 : 16

    Component.onCompleted: {
        showDraft()
        refresh()
        launcher.loadModels(chosen.agent)
    }
    onComputerChanged: {
        closeMenus()
        refresh()
    }
    onAvailableChanged: {
        if (available && visible)
            refresh()
        else if (!available && !where.menu.visible)
            closeMenus()
    }
    onProjectIdChanged: launchRequest = ""
    onUserIdChanged: projectId = ""
    onVisibleChanged: {
        launchRequest = ""
        if (visible) {
            refresh()
            focusPrompt()
        }
    }

    Instantiator {
        model: root.menus

        Connections {
            required property LauncherDropdown modelData

            target: modelData

            function onClosed() {
                root.menuClosed()
            }
        }
    }
    Connections {
        target: root.launcher

        function onUsageSourcesChanged() {
            if (root.visible)
                root.launcher.refreshUsage()
        }
    }
    Connections {
        target: Models.DesktopFiles

        function onDirectoryPicked(purpose: string, path: string) {
            if (purpose === "launcher" && root.visible && !root.computer)
                root.draft.setFolder("", path)
        }
    }
    Connections {
        target: root.draft

        function onChanged() {
            root.showDraft()
        }
    }
    Connections {
        target: Models.SessionActions

        function onLaunched(id: string) {
            if (id === root.launchRequest) {
                root.launchRequest = ""
                root.projectId = ""
                root.started()
            }
        }
    }
    Connections {
        target: Qt.application

        function onStateChanged() {
            if (root.available && Qt.application.state === Qt.ApplicationActive)
                root.launcher.refresh(false)
        }
    }

    component CommandWord: Text {
        height: KodosiTheme.scaled(26)
        verticalAlignment: Text.AlignVCenter
        textFormat: Text.PlainText
        elide: Text.ElideMiddle
        font: root.commandFont
    }

    Item {
        id: preview

        readonly property real bodyHeight: Math.max(root.centered ? 124 : 92, terminalBody.implicitHeight + 32)

        Layout.alignment: root.centered ? Qt.AlignHCenter : Qt.AlignLeft
        Layout.preferredWidth: Math.min(560, root.width)
        implicitHeight: band.height + bodyHeight

        Raised {
            anchors.fill: parent
            radius: KodosiTheme.radiusLg
            fill: root.look.terminal
            rim: false
        }
        Rectangle {
            id: band

            width: parent.width
            height: 42
            topLeftRadius: KodosiTheme.radiusLg
            topRightRadius: KodosiTheme.radiusLg
            color: root.look.band

            LauncherTabs {
                anchors.fill: parent
                agents: root.launcher.agents
                agent: chosen.agent
                look: root.look
                onPicked: agent => {
                    root.draft.selectComputer(root.computer)
                    root.launcher.chooseAgent(agent)
                    root.focusPrompt()
                }
            }
            Row {
                anchors.right: parent.right
                anchors.rightMargin: where.chooses || where.offline || root.inSheet ? 6 : 12
                anchors.verticalCenter: parent.verticalCenter
                anchors.verticalCenterOffset: 2
                spacing: 5

                LauncherComputer {
                    id: where

                    anchors.verticalCenter: parent.verticalCenter
                    computer: root.computer
                    name: root.computerName
                    offline: !root.available || (!Models.Account.online && Models.Devices.hasOtherDevices)
                    look: root.look
                    onPicked: computer => {
                        root.draft.selectComputer(computer)
                        Models.DesktopSettings.lastComputer = computer
                    }
                }
                KIconButton {
                    anchors.verticalCenter: parent.verticalCenter
                    visible: root.inSheet
                    glyph: "close"
                    terminalLook: root.look
                    size: 26
                    Accessible.name: qsTr("Close")
                    onClicked: root.closeRequested()
                }
            }
        }
        TapHandler {
            id: bodyTap

            onTapped: eventPoint => {
                if (!commandLine.contains(commandLine.mapFromItem(bodyTap.parent, eventPoint.position)))
                    root.focusPrompt()
            }
        }
        Column {
            id: terminalBody

            x: 16
            y: band.height + 14
            width: preview.width - 32
            spacing: 8

            Item {
                id: commandLine

                property real rowEnd: 0
                property real rowTop: 0
                readonly property bool inline: chosen.info === null && width - rowEnd >= Math.max(120, promptInput.fitWidth)

                width: parent.width
                implicitHeight: !promptInput.visible ? keys.height
                    : inline ? Math.max(keys.height, rowTop + promptScroll.height) : keys.height + 6 + promptScroll.height

                Flow {
                    id: keys

                    width: parent.width
                    spacing: 6
                    onPositioningComplete: {
                        const shown = Array.from(children).filter(child => child.visible && child.width > 0)
                        commandLine.rowTop = Math.max(0, ...shown.map(child => child.y))
                        commandLine.rowEnd = spacing
                            + Math.max(0, ...shown.filter(child => child.y === commandLine.rowTop).map(child => child.x + child.width))
                    }

                    PickerKey {
                        id: folderKey

                        enabled: root.available
                        title: folders.folderName(root.directory)
                        Accessible.name: qsTr("Folder")
                        tip: open ? "" : folders.shown(root.directory)
                        glyph: KIcon { size: KodosiTheme.scaled(13); name: "folder"; solid: true; color: KodosiTheme.tileTeal }
                        menu: LauncherDropdown {
                            id: folderMenu

                            parent: folderKey
                            onOpened: {
                                folders.reset()
                                root.launcher.listFolders()
                            }
                            onClosed: {
                                if (root.computer)
                                    root.launcher.closeFolders()
                            }

                            contentItem: LauncherFolders {
                                id: folders

                                launcher: root.launcher
                                computer: root.computer
                                computerName: root.computerName
                                directory: root.directory
                                onPicked: path => {
                                    root.draft.setFolder(root.computer, path)
                                    folderMenu.close()
                                }
                                onChooseLocal: {
                                    folderMenu.close()
                                    Models.DesktopFiles.requestDirectory("launcher", root.directory)
                                }
                                onClosed: folderMenu.close()
                            }
                        }
                    }
                    CommandWord {
                        text: "❯"
                        color: root.look.accent
                        Accessible.ignored: true
                    }
                    CommandWord {
                        visible: chosen.installed
                        text: chosen.info?.program ?? ""
                        color: KodosiTheme.mix(Identity.kindTint(chosen.agent), root.look.ink, 0.35)
                    }
                    UsageDial {
                        visible: !accountKey.visible && limit !== null
                        limit: chosen.usage
                        look: root.look
                        size: KodosiTheme.scaled(24)
                        ToolTip.visible: usageHover.hovered
                        ToolTip.text: limit ? Models.Launcher.spokenWithReset(limit, Date.now()) : ""
                        ToolTip.delay: Tip.delay

                        HoverHandler { id: usageHover }
                    }
                    LauncherAccountKey {
                        id: accountKey

                        choice: chosen
                    }
                    LauncherModelKey {
                        id: modelKey

                        choice: chosen
                    }
                    LauncherModesKey {
                        id: modesKey

                        choice: chosen
                    }
                    CommandWord {
                        visible: root.installs
                        text: chosen.info?.install ?? ""
                        color: root.look.inkMuted
                    }
                    Item {
                        visible: root.installs
                        width: 12
                        height: KodosiTheme.scaled(26)

                        CursorBlock {
                            anchors.centerIn: parent
                            width: 9
                            height: 18
                            blinks: true
                            color: root.look.accent
                        }
                    }
                }
                KScrollView {
                    id: promptScroll

                    visible: !root.installs
                    x: commandLine.inline ? commandLine.rowEnd : 0
                    y: commandLine.inline ? commandLine.rowTop : keys.height + 6
                    width: commandLine.inline ? commandLine.width - commandLine.rowEnd : commandLine.width
                    height: Math.min(Math.ceil(promptInput.implicitHeight), KodosiTheme.scaled(160))
                    contentWidth: availableWidth

                    LauncherPrompt {
                        id: promptInput

                        command: chosen.agent.length === 0
                        hint: chosen.info ? qsTr("Type a task") : qsTr("Type a command")
                        clearsOnEscape: !root.inSheet
                        Accessible.name: chosen.info ? qsTr("First prompt") : qsTr("Command")
                        onCommandChanged: root.showDraft()
                        onTextChanged: root.draft.edit(command, text, root.computer, root.directory)
                        onSubmitted: root.start()
                    }
                }
            }
        }
    }

    RowLayout {
        Layout.alignment: root.centered ? Qt.AlignHCenter : Qt.AlignLeft
        spacing: 10

        PickerKey {
            id: projectKey

            visible: root.projects.length > 0 || root.projectId.length > 0
            enabled: !Models.SessionActions.busy
            title: root.projectName
            Accessible.name: qsTr("Project")
            tip: open ? "" : Accessible.name
            glyph: KIcon { size: KodosiTheme.scaled(14); name: "projects"; color: root.look.inkMuted }
            menu: PickerMenu {
                parent: projectKey
                listWidth: 250
                rows: [{ id: "", title: qsTr("No project"), current: !root.projectId }]
                    .concat(root.projects.map(project => ({ id: project.id, title: project.name, current: project.id === root.projectId })))
                onPicked: id => {
                    root.projectId = id
                    close()
                }
            }
        }
        KButton {
            variant: KButton.Primary
            iconName: "return"
            iconTrailing: true
            enabled: root.ready && !Models.SessionActions.busy
            working: Models.SessionActions.busy
            text: !chosen.info ? qsTr("Open a terminal") : root.installs ? qsTr("Install %1").arg(chosen.label) : qsTr("Start %1").arg(chosen.label)
            onClicked: root.start()
        }
        KIconButton {
            visible: root.computer.length === 0
            glyph: "history"
            size: 32
            Accessible.name: qsTr("Resume a conversation")
            onClicked: root.resumeRequested()
        }
    }
}
