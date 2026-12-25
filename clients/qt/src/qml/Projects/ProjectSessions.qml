pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Layouts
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
        && Models.Stage.staged.indexOf(shownTerminal) >= 0 && sessionIds.indexOf(shownTerminal) >= 0
    /// One's own sessions outside of this project.
    readonly property var mine: {
        const rest = [].concat(...Object.values(Models.Sessions.ofFriend), Models.Sessions.ofProject[Models.Projects.selectedProjectId] || [])
        return Models.Sessions.ids.filter(id => !rest.includes(id))
    }

    function takeKeys(): void {
        projectStage.tile?.forceTerminalFocus();
    }
    function newTerminal(): void {
        Ask.launcher(Models.Projects.selectedProjectId);
    }

    spacing: 0

    Connections {
        function onActivated() {
            Qt.callLater(root.takeKeys);
        }

        target: Models.SessionOpener
    }

    component MySessions: MenuItems {
        model: root.mine

        KMenuItem {
            required property string modelData
            readonly property var session: Models.Sessions.of(modelData).fields

            text: session.name || ""
            agent: session.program || ""
            iconName: "terminal"
            onTriggered: Models.SessionActions.attachProject(modelData, Models.Projects.selectedProjectId)
        }
    }

    Repeater {
        model: Models.Projects.members.filter(member => (member.friendOnlyTerminals || 0) > 0)

        FriendOnlyNote {
            Layout.fillWidth: true
            Layout.maximumWidth: 560
            Layout.leftMargin: 8
            Layout.rightMargin: 8
            Layout.bottomMargin: 8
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
            TabStrip {
                id: tabs

                anchors.fill: parent
                anchors.margins: 3

                Repeater {
                    id: tabList

                    model: root.sessionIds.length

                    ProjectTab {
                        id: tab

                        required property int index

                        sessionId: root.sessionIds[index] || ""
                        selected: root.shownTerminal === sessionId && terminal.active
                        onMenuAsked: position => terminalMenu.openFor(sessionId, tab, position)
                    }
                }
                KIconButton {
                    glyph: "add"
                    size: 28
                    Accessible.name: qsTr("Add session")
                    open: addMenu.opened
                    onClicked: addMenu.toggle()

                    KeyPopup {
                        id: addMenu
                        sourceComponent: KMenu {
                            id: additions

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
                            MySessions { menu: additions; after: 3 }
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
            onWideChosen: chosen => Models.Projects.setPresentation("canvasWide", chosen)
            onWidthChosen: chosen => Models.Projects.setPresentation("canvasWidth", chosen)
            onAsked: tile?.forceTerminalFocus()

            Loader {
                id: terminal
                anchors.fill: parent
                active: root.terminalShown
                sourceComponent: SessionTile {
                    sessionId: root.shownTerminal
                    projectEmbedded: true
                    joined: true
                    canvasOpen: projectStage.open
                    interactionEnabled: root.open && !Models.Windows.modalOpen && !projectStage.zoomed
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
                visible: root.mine.length > 0
                text: qsTr("Share one of mine")
                onClicked: mineMenu.toggle()

                KeyPopup {
                    id: mineMenu
                    sourceComponent: KMenu {
                        id: mineList

                        MySessions { menu: mineList }
                    }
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

                        ProjectSessionCard {
                            id: card

                            width: grid.cardWidth
                            onMenuAsked: position => terminalMenu.openFor(modelData, card, position)
                        }
                    }
                }
            }
        }
    }

    Later {
        id: terminalMenu

        property string sessionId: ""

        function openFor(id: string, item: Item, position: point): void {
            sessionId = id;
            (made() as KMenu).popupFor(item, position);
        }

        sourceComponent: KMenu {
            KMenuItem {
                text: qsTr("Remove from project")
                iconName: "leave"
                onTriggered: Models.SessionActions.attachProject(terminalMenu.sessionId, "")
            }
        }
    }
}
