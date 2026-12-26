pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import QtQuick.Layouts
import Kodosi.Models 1.0 as Models

Item {
    id: root

    readonly property bool collapsed: !Models.Workbench.sidebarOpen
    readonly property bool dosi: Models.Workbench.dosiOpen && !collapsed
    readonly property var pins: Models.Stage.pins
    /// The parts of the list: what is unread, what is pinned, then each folder of each computer. A
    /// session stands in one of them only.
    readonly property var groups: {
        const section = Models.Stage.unreads
        const listed = Models.Sessions.ids
        const unreads = listed.filter(id => section.includes(id))
        const pinned = pins.filter(id => listed.includes(id) && !section.includes(id))
        const groups = []
        if (unreads.length > 0)
            groups.push({ unreads: true, sessions: unreads })
        if (pinned.length > 0)
            groups.push({ pinned: true, name: qsTr("Pinned"), sessions: pinned })
        for (const computer of Models.Sessions.computers) {
            const folders = computer.folders.map(folder => ({
                computer: computer, folder: folder, name: folder.name || "",
                sessions: folder.sessionIds.filter(id => !section.includes(id) && !pins.includes(id))
            })).filter(group => group.sessions.length > 0)
            folders.forEach((group, index) => group.first = index === 0)
            groups.push(...folders)
        }
        return groups
    }
    readonly property var projects: Models.Projects.projects
    readonly property bool accountReady: Models.Account.ready
    readonly property var approvalSign: Models.Sessions.signNamed("hand")
    readonly property string selection: {
        switch (Models.Workbench.page) {
        case Models.Workbench.Sessions: return Models.Stage.selected.length > 0 ? "terminal:" + Models.Stage.selected : ""
        case Models.Workbench.Projects: return Models.Projects.selectedProjectId.length > 0 ? "project:" + Models.Projects.selectedProjectId : ""
        case Models.Workbench.People: return "people"
        default: return "settings"
        }
    }
    readonly property string signInText: Models.Account.signedIn ? qsTr("Approve this device")
        : Models.Account.signingIn ? qsTr("Signing in…") : qsTr("Sign in")

    /// Opens the Account section, at its code field when a device waits for approval.
    function showAccount(): void {
        Models.Workbench.showSettings(Models.Workbench.Account, Models.Devices.requests.length > 0)
    }

    Accessible.name: qsTr("Projects and sessions")
    Accessible.role: Accessible.Pane
    implicitWidth: Models.Workbench.sidebarWidth

    Component.onCompleted: Fold.stage = root
    onCollapsedChanged: {
        if (!collapsed)
            arrive.play();
    }

    Shown {
        anchors.fill: parent
        shown: root.collapsed
        sourceComponent: SidebarRail {
            projects: root.projects
            sessions: root.groups.reduce((all, group) => all.concat(group.sessions || []), [])
            selection: root.selection
            accountReady: root.accountReady
            signInText: root.signInText
            approvalSign: root.approvalSign
            onAccountRequested: root.showAccount()
        }
    }

    ColumnLayout {
        anchors.fill: parent
        visible: !root.collapsed
        // The words come when the marks of the thin form are on their way to them.
        opacity: arrive.progress
        transform: Arrive { id: arrive; delay: 200; rise: 0 }
        spacing: 0

        RowLayout {
            Layout.fillWidth: true
            Layout.preferredHeight: KodosiTheme.drawsTitleBar ? KodosiTheme.titleBarHeight : -1
            Layout.leftMargin: root.dosi ? 10 : 16
            Layout.rightMargin: 8
            Layout.topMargin: KodosiTheme.drawsTitleBar ? 3 : 14
            spacing: 2

            KKey {
                id: back

                Layout.preferredHeight: 26
                Layout.rightMargin: 6
                visible: root.dosi
                implicitWidth: implicitContentWidth + leftPadding + rightPadding
                leftPadding: 7
                rightPadding: 10
                give: 0.95
                tip: Accessible.name
                underlined: true
                Accessible.name: qsTr("Back to sessions and projects")
                onClicked: Models.Workbench.dosiOpen = false

                background: Bezel {
                    radius: KodosiTheme.radiusSm
                    quiet: true
                    pressed: back.pressed
                    fill: KodosiTheme.buttonFace(back.hovered)
                }
                contentItem: Row {
                    spacing: 3

                    KIcon {
                        anchors.verticalCenter: parent.verticalCenter
                        size: 12
                        name: "chevron-left"
                        color: KodosiTheme.ink
                    }
                    Footnote {
                        anchors.verticalCenter: parent.verticalCenter
                        text: qsTr("Back")
                        color: KodosiTheme.ink
                        font.weight: Font.DemiBold
                    }
                }
            }
            Wordmark {
                size: 16
            }
            Item { Layout.fillWidth: true }
            KIconButton {
                id: dosiCanvas

                readonly property bool shown: Models.Workbench.dosiCanvasShown
                readonly property bool news: !shown && ((Models.Canvas.views[Models.Dosi.canvas.id] || ({})).new || []).length > 0

                visible: root.dosi && !!Models.Dosi.canvas.id
                glyph: "canvas"
                active: shown
                Accessible.name: shown ? qsTr("Hide canvas") : qsTr("Canvas")
                Accessible.description: news ? qsTr("Something new") : ""
                onClicked: {
                    if (!shown)
                        Models.Canvas.open(Models.Dosi.canvas.id)
                    Models.Workbench.dosiCanvasShown = !shown
                }

                BreathingDot {
                    x: parent.width - 7
                    y: 1
                    size: 6
                    color: KodosiTheme.look.glowOrange
                    visible: dosiCanvas.news
                }
            }
            KIconButton {
                visible: root.dosi && !Models.Dosi.empty
                glyph: "compose"
                open: newChat.opened
                Accessible.name: qsTr("New chat")
                onClicked: newChat.toggle()

                KeyPopup {
                    id: newChat
                    trailing: true
                    gap: 8
                    sourceComponent: DosiNewChat {}
                }
            }
            KIconButton {
                glyph: "search"
                Accessible.name: qsTr("Go to…")
                tip: Models.Shortcuts.hints.goTo ? qsTr("Go to… (%1)").arg(Models.Shortcuts.hints.goTo) : qsTr("Go to…")
                onClicked: Ask.palette()
            }
            KIconButton {
                glyph: "sidebar"
                Accessible.name: qsTr("Hide sidebar")
                onClicked: Models.Workbench.sidebarOpen = false
            }
        }
        RowLayout {
            Layout.fillWidth: true
            Layout.leftMargin: 12
            Layout.rightMargin: 12
            Layout.topMargin: KodosiTheme.drawsTitleBar ? 10 : 14
            Layout.bottomMargin: 6
            spacing: 8
            visible: !root.dosi

            Item {
                Layout.fillWidth: true
                implicitHeight: 34

                Bezel {
                    anchors.fill: parent
                    fill: newTerminal.hovered ? KodosiTheme.accentHover : KodosiTheme.accent
                    pressed: newTerminal.pressed
                    opacity: newSpot.hidden ? 0 : 1

                    FoldSpot {
                        id: newSpot
                        anchors.fill: parent
                        key: "new"
                        place: "row"
                        fill: KodosiTheme.accent
                        radius: KodosiTheme.radiusMd
                    }
                }
                KKey {
                    id: newTerminal
                    anchors.fill: parent
                    Accessible.name: qsTr("New")
                    give: 0.98
                    underlined: true
                    focusInk: KodosiTheme.accentInk
                    contentItem: RowLayout {
                        id: newTerminalRow
                        spacing: 7
                        opacity: newSpot.hidden ? 0 : 1
                        KIcon { Layout.leftMargin: 12; size: KodosiTheme.scaled(13); name: "add"; color: KodosiTheme.accentInk }
                        PlainLabel { id: newTerminalTitle; Layout.fillWidth: true; text: qsTr("New"); color: KodosiTheme.accentInk; font.weight: Font.DemiBold }
                        Caption {
                            Layout.rightMargin: 10
                            visible: 12 + KodosiTheme.scaled(13) + 2 * newTerminalRow.spacing + Math.ceil(newTerminalTitle.implicitWidth) + Math.ceil(implicitWidth) + 10 <= newTerminalRow.width
                            text: Models.Shortcuts.hints.newTerminal
                            color: KodosiTheme.alpha(KodosiTheme.accentInk, 0.6)
                            opacity: newTerminal.hovered ? 1 : 0

                            Behavior on opacity { NumberAnimation { duration: KodosiTheme.motionHover } }
                        }
                    }
                    onClicked: Ask.launcher("")
                }
            }
            SegmentedPill {
                symbolic: true
                radius: KodosiTheme.radiusMd
                currentValue: Models.Stage.mode === Models.Stage.Focus ? "single" : "grid"
                options: [
                    { value: "single", icon: "single", label: qsTr("Single view") },
                    { value: "grid", icon: "grid", label: qsTr("Grid view") }
                ]
                onActivated: value => {
                    Models.Workbench.page = Models.Workbench.Sessions
                    Models.Stage.mode = value === "single" ? Models.Stage.Focus : Models.Stage.Grid
                }
            }
        }
        Shown {
            Layout.fillWidth: true
            Layout.fillHeight: true
            shown: root.dosi
            sourceComponent: DosiPanel {}
        }
        Shown {
            Layout.fillWidth: true
            Layout.fillHeight: true
            shown: !root.dosi && !root.collapsed
            sourceComponent: SidebarList {
                groups: root.groups
                projects: root.projects
                selection: root.selection
                accountReady: root.accountReady
                approvalSign: root.approvalSign
            }
        }
        DosiRow {
            Layout.fillWidth: true
            Layout.leftMargin: 8
            Layout.rightMargin: 8
            Layout.topMargin: 6
            visible: !root.dosi && Models.Dosi.on
        }
        Column {
            Layout.fillWidth: true
            Layout.leftMargin: root.accountReady ? 7 : 12
            Layout.rightMargin: 12
            Layout.topMargin: 8
            Layout.bottomMargin: KodosiTheme.frameInset
            spacing: 2
            visible: !root.dosi

            RowLayout {
                width: parent.width
                spacing: root.accountReady ? 4 : 8

                KKey {
                    id: signInButton

                    readonly property bool approving: Models.Account.signedIn

                    Layout.fillWidth: true
                    implicitHeight: 34
                    visible: !root.accountReady
                    give: 0.97
                    underlined: true
                    Accessible.name: root.signInText

                    background: Bezel {
                        quiet: true
                        pressed: signInButton.pressed
                        fill: KodosiTheme.buttonFace(signInButton.hovered)
                    }
                    contentItem: RowLayout {
                        spacing: 9

                        SlotMark {
                            Layout.leftMargin: 8
                            visible: !signInButton.approving
                            glyph: "person.fill"
                            tint: KodosiTheme.inkMuted
                            size: 20
                        }
                        ShimmerText {
                            Layout.fillWidth: true
                            Layout.leftMargin: signInButton.approving ? 12 : 0
                            text: root.signInText
                            active: Models.Account.signingIn
                            color: KodosiTheme.ink
                            font.pixelSize: KodosiTheme.fontBody
                            font.weight: Font.DemiBold
                            elide: Text.ElideRight
                        }
                        StatusSign {
                            Layout.rightMargin: 8
                            session: signInButton.approving ? root.approvalSign : null
                        }
                    }
                    onClicked: Ask.signIn()
                }
                KKey {
                    id: account

                    implicitWidth: 34
                    implicitHeight: 34
                    visible: root.accountReady
                    give: 0.95
                    tip: Identity.selfName
                    underlined: true
                    Accessible.name: qsTr("Account")

                    contentItem: Item {
                        PersonAvatar { anchors.centerIn: parent; name: Identity.selfName; size: 24; isSelf: true }
                        StatusSign {
                            anchors.right: parent.right
                            anchors.top: parent.top
                            session: Models.Devices.requests.length > 0 ? root.approvalSign : null
                            size: 9
                            backing: KodosiTheme.ground
                        }
                    }
                    radius: KodosiTheme.radiusMd
                    fill: KodosiTheme.alpha(KodosiTheme.ink, account.hovered ? 0.06 : 0)
                    onClicked: root.showAccount()
                }
                SidebarMenu {
                    Layout.fillWidth: root.accountReady
                    named: root.accountReady || !Models.Account.signedIn
                    selected: root.selection === "people" || root.selection === "settings"
                }
            }
        }
    }

    HoverHandler {
        onHoveredChanged: Fold.pointing = hovered
        onPointChanged: Fold.pointer = point.position
    }
    MouseArea {
        anchors.top: parent.top
        anchors.bottom: parent.bottom
        anchors.right: parent.right
        anchors.rightMargin: -4
        width: 8
        visible: !root.collapsed
        cursorShape: Qt.SizeHorCursor
        preventStealing: true
        Accessible.ignored: true
        onPositionChanged: mouse => {
            if (pressed)
                Models.Workbench.resizeSidebar(mapToItem(root, mouse.x, 0).x)
        }
    }
    DosiFold {
        anchors.fill: parent
        z: 10
    }
}
