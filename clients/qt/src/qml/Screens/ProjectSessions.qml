pragma ComponentBehavior: Bound
pragma Translator: "ProjectContent"

import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts
import QtQuick.Templates as T
import Kodosi 1.0
import Kodosi.Models 1.0 as Models

/// The sessions of the project as tabs, and under them the open one or a card for each.
ColumnLayout {
    id: root

    /// The page shows the sessions. The open one stays while the chat covers it.
    required property bool open
    readonly property var presentation: Models.Projects.presentation
    readonly property var sessionIds: Models.Projects.sessionIds
    readonly property string shownTerminal: presentation.terminal || ""
    readonly property bool terminalShown: open && shownTerminal.length > 0
        && Models.DesktopState.stagedSessionIds.indexOf(shownTerminal) >= 0 && sessionIds.indexOf(shownTerminal) >= 0
    readonly property var mine: Models.Sessions.listedSessions.filter(session => session.isOwner === true
        && session.projectId !== Models.Projects.selectedProjectId)

    signal inspectSessionRequested(string sessionId)
    signal shareSessionRequested(string sessionId)
    signal newTerminalRequested(string projectId)

    function takeKeys(): void {
        projectStage.tile?.forceTerminalFocus();
    }
    function newTerminal(): void {
        newTerminalRequested(Models.Projects.selectedProjectId);
    }
    function openTerminalMenu(sessionId: string, source: Item, position: point): void {
        terminalMenu.sessionId = sessionId;
        terminalMenu.popupFor(source, position);
    }

    spacing: 0

    Connections {
        function onActivated() {
            Qt.callLater(root.takeKeys);
        }

        target: Models.SessionActions
    }

    component MySessions: MenuItems {
        model: root.mine

        KMenuItem {
            required property var modelData

            text: modelData.name
            agent: modelData.program || ""
            iconName: "terminal"
            onTriggered: Models.SessionActions.attachProject(modelData.id, Models.Projects.selectedProjectId)
        }
    }

    Repeater {
        model: Models.Projects.members.filter(member => (member.friendOnlyTerminals || 0) > 0)
        delegate: Rectangle {
            id: friendOnlyNote

            required property var modelData
            readonly property bool asked: Models.People.outgoing.some(request => request.userId === modelData.userId)

            Layout.fillWidth: true
            Layout.maximumWidth: 560
            Layout.leftMargin: 8
            Layout.rightMargin: 8
            Layout.bottomMargin: 8
            implicitHeight: friendOnlyRow.implicitHeight + 12
            radius: KodosiTheme.radiusMd
            color: KodosiTheme.raised

            RowLayout {
                id: friendOnlyRow

                anchors.fill: parent
                anchors.leftMargin: 12
                anchors.rightMargin: friendOnlyNote.asked ? 12 : 6
                spacing: 10

                KIcon { size: KodosiTheme.scaled(14); name: "friends"; color: KodosiTheme.inkMuted }
                PlainLabel {
                    text: qsTr("%1 shares sessions here with friends only.").arg(friendOnlyNote.modelData.displayName || friendOnlyNote.modelData.handle)
                    font.pixelSize: KodosiTheme.fontFootnote
                    wraps: true
                }
                Footnote {
                    visible: friendOnlyNote.asked
                    text: qsTr("Request sent")
                }
                KButton {
                    visible: !friendOnlyNote.asked
                    compact: true
                    variant: KButton.Tinted
                    text: qsTr("Add friend")
                    onClicked: Models.People.befriend(friendOnlyNote.modelData.handle)
                }
            }
        }
    }
    RowLayout {
        Layout.fillWidth: true
        Layout.leftMargin: 8
        Layout.rightMargin: 8
        Layout.bottomMargin: 8
        visible: root.sessionIds.length > 0
        spacing: 4

        Item {
            Layout.maximumWidth: root.width - 16
            implicitWidth: tabs.implicitWidth + 6
            implicitHeight: 34

            Well { anchors.fill: parent; radius: 17 }
            Flickable {
                anchors.fill: parent
                anchors.margins: 3
                contentWidth: tabs.implicitWidth
                clip: true
                boundsBehavior: Flickable.StopAtBounds

                Row {
                    id: tabs
                    spacing: 2

                    Repeater {
                        id: tabList

                        model: root.sessionIds.length

                        KKey {
                            id: tab

                            required property int index
                            readonly property string sessionId: root.sessionIds[index] || ""
                            readonly property var session: Models.Sessions.sessions.find(item => item.id === sessionId) || ({})
                            readonly property bool selected: root.shownTerminal === sessionId && terminal.active
                            readonly property var viewers: Identity.viewers(session)
                            readonly property Look look: KodosiTheme.lookNamed(session.look)

                            height: 28
                            implicitWidth: tabRow.implicitWidth + 20
                            radius: height / 2
                            focusInk: look.accentStrong
                            tip: session.folderName ? qsTr("%1 on %2").arg(session.folderName, session.hostLabel || "") : session.hostLabel || ""
                            Accessible.name: session.name || qsTr("Session")
                            Accessible.role: Accessible.PageTab
                            Accessible.selected: selected

                            contentItem: Item {
                                RowLayout {
                                    id: tabRow
                                    x: 6
                                    anchors.verticalCenter: parent.verticalCenter
                                    spacing: 7

                                    AgentMark { program: tab.session.program || ""; size: 18; asleep: !tab.selected; session: tab.session }
                                    Footnote {
                                        text: tab.session.name || qsTr("Session")
                                        color: tab.selected ? tab.look.ink : tab.hovered ? KodosiTheme.ink : KodosiTheme.inkMuted
                                        font.weight: Font.Medium
                                    }
                                    AvatarStack { visible: tab.viewers.length > 0; userIds: tab.viewers; size: 16; limit: 2; look: tab.selected ? tab.look : KodosiTheme.look; ring: tab.selected ? tab.look.bandSelected : KodosiTheme.well }
                                    HelperMarks { session: tab.session }
                                    StatusSign { session: tab.session; look: tab.selected ? tab.look : KodosiTheme.look; unseen: Models.Sessions.unseen.indexOf(tab.sessionId) >= 0 && !tab.selected; size: 12 }
                                }
                            }
                            background: Rectangle {
                                radius: height / 2
                                color: tab.look.bandSelected
                                visible: tab.selected
                            }
                            onClicked: Models.SessionActions.activateInProject(sessionId)
                            T.ContextMenu.onRequested: position => {
                                if (tab.session.isOwner === true)
                                    root.openTerminalMenu(tab.sessionId, tab, position)
                            }
                        }
                    }
                    KIconButton {
                        id: addButton
                        glyph: "add"
                        size: 28
                        Accessible.name: qsTr("Add session")
                        open: addMenu.visible
                        onClicked: addMenu.popup(addButton, 0, addButton.height + 4)

                        KMenu {
                            id: addMenu
                            KMenuItem { text: qsTr("New session"); iconName: "add"; onTriggered: root.newTerminal() }
                            KMenuSeparator { visible: root.mine.length > 0 }
                            Caption {
                                visible: root.mine.length > 0
                                height: visible ? implicitHeight : 0
                                leftPadding: 10
                                topPadding: 4
                                bottomPadding: 2
                                text: qsTr("Share one of mine")
                                font.weight: Font.Medium
                            }
                            MySessions { menu: addMenu; after: 3 }
                        }
                    }
                }
            }
        }
        Item { Layout.fillWidth: true }
    }
    Item {
        Layout.fillWidth: true
        Layout.fillHeight: true

        CanvasStage {
            id: projectStage

            readonly property SessionTile tile: terminal.item as SessionTile
            readonly property int shownAt: root.sessionIds.indexOf(root.shownTerminal)
            readonly property Item shownTab: visible && tabList.count > shownAt ? tabList.itemAt(shownAt) : null

            look: tile?.look ?? KodosiTheme.look
            chatting: tile?.chatting ?? false
            anchors.fill: parent
            anchors.leftMargin: 6
            anchors.rightMargin: 6
            anchors.bottomMargin: 6
            visible: root.terminalShown
            always: true
            projectEmbedded: true
            radius: KodosiTheme.radiusXl
            tab: {
                if (!shownTab)
                    return Qt.rect(0, 0, 0, 0);
                const from = Place.within(shownTab, root);
                const here = Place.within(projectStage, root);
                return Qt.rect(from.x - here.x, from.y - here.y, shownTab.width, shownTab.height);
            }
            canvasSession: root.terminalShown && root.presentation.showsCanvas === true ? tile?.session : null
            wide: root.presentation.canvasWide === true
            chosenWidth: root.presentation.canvasWidth || 0
            onHideRequested: Models.AppState.closeCanvas(root.shownTerminal)
            onWideChosen: chosen => Models.Projects.setPresentation("canvasWide", chosen)
            onWidthChosen: chosen => Models.Projects.setPresentation("canvasWidth", chosen)
            onAsked: tile?.forceTerminalFocus()
            onInspectSessionRequested: id => root.inspectSessionRequested(id)
            onShareSessionRequested: id => root.shareSessionRequested(id)
            onCloseRequested: tile?.requestClose()
            onFindRequested: tile?.findInChat()

            Loader {
                id: terminal
                anchors.fill: parent
                active: root.terminalShown
                sourceComponent: SessionTile {
                    sessionId: root.shownTerminal
                    projectEmbedded: true
                    joined: true
                    canvasOpen: projectStage.open
                    interactionEnabled: root.open && !Models.DesktopState.modalOpen && !projectStage.zoomed
                    onInspectSessionRequested: id => root.inspectSessionRequested(id)
                    onShareSessionRequested: id => root.shareSessionRequested(id)
                    onCanvasRequested: section => Models.AppState.openCanvas(root.shownTerminal, section)
                    Component.onCompleted: Qt.callLater(offerKeys)
                }
            }
        }
        EmptyState {
            anchors.centerIn: parent
            width: Math.min(360, parent.width - 40)
            visible: !terminal.active && root.sessionIds.length === 0
            title: qsTr("No sessions here yet")
            message: qsTr("Add one. Your friends in the project get full control.")
            art: Item {
                implicitWidth: 190
                implicitHeight: 96

                DashedSlot { anchors.fill: parent; radius: KodosiTheme.radiusLg }
                Row {
                    x: 16
                    y: 16
                    spacing: 8

                    Text {
                        anchors.verticalCenter: parent.verticalCenter
                        text: ">"
                        textFormat: Text.PlainText
                        color: KodosiTheme.inkFaint
                        font.family: "monospace"
                        font.pixelSize: 16
                        font.weight: Font.Black
                        Accessible.ignored: true
                    }
                    CursorBlock { width: 11; height: 20; blinks: true }
                }
            }

            KButton { text: qsTr("New session"); iconName: "add"; variant: KButton.Primary; onClicked: root.newTerminal() }
            KButton {
                id: shareMine
                visible: root.mine.length > 0
                text: qsTr("Share one of mine")
                onClicked: mineMenu.popup(shareMine, 0, shareMine.height + 4)

                KMenu {
                    id: mineMenu

                    MySessions { menu: mineMenu }
                }
            }
        }
        KScrollView {
            id: openGrid
            anchors.fill: parent
            visible: !terminal.active && root.sessionIds.length > 0
            contentWidth: availableWidth

            ColumnLayout {
                x: 22
                width: openGrid.availableWidth - 44
                spacing: 14

                PlainLabel { Layout.topMargin: 14; text: qsTr("Open a session"); font.pixelSize: KodosiTheme.fontTitle; font.weight: Font.DemiBold }
                CardGrid {
                    id: grid
                    Layout.fillWidth: true
                    minimum: 240

                    Repeater {
                        model: root.sessionIds

                        KKey {
                            id: card

                            required property string modelData
                            readonly property var session: Models.Sessions.sessions.find(entry => entry.id === modelData) || ({})
                            readonly property var viewers: Identity.viewers(session)
                            readonly property string summary: Models.DesktopSettings.summaryFirst ? session.summary || "" : ""

                            width: grid.cardWidth
                            height: 62
                            radius: KodosiTheme.radiusLg
                            give: 0.98
                            Accessible.name: session.name || ""
                            background: Raised { radius: KodosiTheme.radiusLg; fill: card.hovered ? KodosiTheme.lifted : KodosiTheme.raised; elevation: card.hovered ? 2 : 1 }
                            contentItem: RowLayout {
                                spacing: 12
                                AgentMark { Layout.leftMargin: 12; program: card.session.program || ""; size: 32; session: card.session }
                                ColumnLayout {
                                    Layout.fillWidth: true
                                    spacing: 2
                                    PlainLabel { Layout.fillWidth: true; text: card.summary || card.session.name || ""; font.weight: Font.DemiBold }
                                    RowLayout {
                                        spacing: 5
                                        KIcon { size: KodosiTheme.scaled(11); name: Models.Devices.computerIcons[card.session.hostDeviceId || ""] || "machines"; color: KodosiTheme.inkFaint }
                                        ActivityLine {
                                            Layout.fillWidth: true
                                            session: card.session
                                            words: card.summary.length > 0 ? card.session.name || "" : card.session.activity || card.session.hostLabel || ""
                                        }
                                    }
                                }
                                HelperMarks {
                                    Layout.rightMargin: cardSign.visible || card.viewers.length > 0 ? 0 : 12
                                    session: card.session
                                }
                                StatusSign {
                                    id: cardSign

                                    Layout.rightMargin: card.viewers.length > 0 ? 0 : 12
                                    session: card.session
                                    unseen: Models.Sessions.unseen.indexOf(card.modelData) >= 0
                                    size: 13
                                }
                                AvatarStack { Layout.rightMargin: 12; visible: card.viewers.length > 0; userIds: card.viewers; size: 20; limit: 2; ring: KodosiTheme.raised }
                            }
                            onClicked: Models.SessionActions.activateInProject(modelData)
                            T.ContextMenu.onRequested: position => {
                                if (card.session.isOwner === true)
                                    root.openTerminalMenu(card.modelData, card, position)
                            }
                        }
                    }
                }
            }
        }
    }

    KMenu {
        id: terminalMenu

        property string sessionId: ""

        KMenuItem {
            text: qsTr("Remove from project")
            iconName: "leave"
            onTriggered: Models.SessionActions.attachProject(terminalMenu.sessionId, "")
        }
    }
}
