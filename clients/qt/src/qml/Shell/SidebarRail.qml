pragma ComponentBehavior: Bound
pragma Translator: "Sidebar"

import Kodosi 1.0
import QtQuick
import QtQuick.Layouts
import Kodosi.Models 1.0 as Models

/// The sidebar when it is closed.
Item {
    id: root

    required property var projects
    required property var sessions
    required property string selection
    required property bool accountReady
    required property string signInText
    required property var approvalSign
    property bool titleBar: false
    property bool notesOffered: false

    signal newTerminalRequested
    signal projectRequested(string id)
    signal accountRequested
    signal resumeRequested
    signal aboutRequested
    signal notesRequested
    signal machinesRequested

    component RailItem: KKey {
        id: item

        property bool selected: false

        anchors.horizontalCenter: parent ? parent.horizontalCenter : undefined
        width: 40
        height: 40
        radius: KodosiTheme.radiusLg
        give: 0.95
        tip: Accessible.name
        Accessible.selected: selected

        background: Item {
            Raised { anchors.fill: parent; radius: KodosiTheme.radiusLg; visible: item.selected }
            Rectangle {
                anchors.fill: parent
                radius: KodosiTheme.radiusLg
                color: KodosiTheme.alpha(KodosiTheme.ink, !item.selected && (item.hovered || item.visualFocus) ? 0.06 : 0)
            }
        }
    }

    ColumnLayout {
        anchors.fill: parent
        spacing: 10

        Column {
            Layout.alignment: Qt.AlignHCenter
            Layout.topMargin: root.titleBar ? (KodosiTheme.titleBarHeight - 28) / 2 + 3 : 10
            spacing: 10

            KIconButton {
                anchors.horizontalCenter: parent.horizontalCenter
                glyph: "sidebar"
                objectName: "sidebar.toggle"
                Accessible.name: qsTr("Show sidebar")
                onClicked: Models.DesktopState.sidebarOpen = true
            }
            KKey {
                id: railNew
                anchors.horizontalCenter: parent.horizontalCenter
                width: 34
                height: 34
                radius: KodosiTheme.radiusMd
                give: 0.95
                tip: Models.Shortcuts.hints.newTerminal ? qsTr("New (%1)").arg(Models.Shortcuts.hints.newTerminal) : qsTr("New")
                objectName: "rail.newTerminal"
                Accessible.name: qsTr("New")
                background: Bezel {
                    radius: KodosiTheme.radiusMd
                    fill: railNew.hovered ? KodosiTheme.accentHover : KodosiTheme.accent
                    pressed: railNew.pressed
                    opacity: railNewSpot.hidden ? 0 : 1

                    FoldSpot {
                        id: railNewSpot
                        anchors.fill: parent
                        key: "new"
                        place: "rail"
                        fill: KodosiTheme.accent
                        radius: KodosiTheme.radiusMd
                    }
                }
                contentItem: Item {
                    KIcon { anchors.centerIn: parent; size: 14; name: "add"; color: KodosiTheme.accentInk; opacity: railNewSpot.hidden ? 0 : 1 }
                }
                onClicked: root.newTerminalRequested()
            }
        }
        Flickable {
            id: railFlick
            Layout.fillWidth: true
            Layout.fillHeight: true
            contentHeight: railColumn.implicitHeight + 12
            clip: true
            boundsBehavior: Flickable.StopAtBounds

            Column {
                id: railColumn
                y: 6
                width: parent.width
                spacing: 6

                Repeater {
                    model: root.projects.length

                    RailItem {
                        id: railProject

                        required property int index
                        readonly property var entry: root.projects[index] || ({})

                        selected: root.selection === "project:" + entry.id
                        Accessible.name: entry.name || ""
                        contentItem: Item {
                            ProjectSigil {
                                id: railSigil
                                anchors.centerIn: parent
                                key: railProject.entry.id || ""
                                size: 26
                                opacity: railProjectSpot.hidden ? 0 : 1

                                FoldSpot {
                                    id: railProjectSpot
                                    anchors.fill: parent
                                    key: "project:" + (railProject.entry.id || "")
                                    place: "rail"
                                    sigil: railProject.entry.id || ""
                                    view: railFlick
                                }
                            }
                            NewDot {
                                x: railSigil.x + railSigil.width - width / 2 - 1
                                y: railSigil.y - height / 2 + 1
                                visible: Models.Projects.unreadProjects.indexOf(railProject.entry.id) >= 0
                                ring: KodosiTheme.ground
                            }
                        }
                        onClicked: root.projectRequested(entry.id)
                    }
                }
                Rectangle {
                    anchors.horizontalCenter: parent.horizontalCenter
                    width: 18
                    height: 1
                    radius: 0.5
                    color: KodosiTheme.alpha(KodosiTheme.hairline, 0.7)
                    visible: root.projects.length > 0 && root.sessions.length > 0
                }
                Repeater {
                    model: root.sessions.length

                    RailItem {
                        id: mark

                        required property int index
                        readonly property var session: root.sessions[index] || ({})
                        readonly property bool connected: session.connectionState === "local" || session.connectionState === "connected"

                        selected: root.selection === "terminal:" + session.id
                        Accessible.name: session.name || ""
                        contentItem: Item {
                            AgentMark {
                                anchors.centerIn: parent
                                program: mark.session.program || ""
                                size: 26
                                asleep: !mark.connected || Models.DesktopState.stagedSessionIds.indexOf(mark.session.id) < 0
                                session: mark.session
                                opacity: railMarkSpot.hidden ? 0 : 1

                                FoldSpot {
                                    id: railMarkSpot
                                    anchors.fill: parent
                                    key: "terminal:" + (mark.session.id || "")
                                    place: "rail"
                                    session: mark.session
                                    asleep: !mark.connected || Models.DesktopState.stagedSessionIds.indexOf(mark.session.id) < 0
                                    view: railFlick
                                }
                            }
                            StatusSign {
                                anchors.right: parent.right
                                anchors.top: parent.top
                                session: mark.session
                                unseen: Models.Sessions.unseen.indexOf(mark.session.id) >= 0
                                size: 9
                                backing: KodosiTheme.ground
                            }
                        }
                        onClicked: Models.SessionActions.activate(session.id)
                    }
                }
            }
        }
        DosiIsland {
            Layout.alignment: Qt.AlignHCenter
            visible: Models.DesktopState.dosiOn
        }
        Column {
            Layout.alignment: Qt.AlignHCenter
            Layout.bottomMargin: 12
            spacing: 6

            RailItem {
                objectName: root.accountReady ? "sidebar.account" : "sidebar.signIn"
                Accessible.name: root.accountReady ? Identity.selfName : root.signInText
                contentItem: Item {
                    PersonAvatar {
                        anchors.centerIn: parent
                        visible: root.accountReady
                        name: Identity.selfName
                        size: 26
                        isSelf: true
                    }
                    SlotMark {
                        anchors.centerIn: parent
                        visible: !Models.Account.signedIn
                        glyph: "person.fill"
                        tint: KodosiTheme.inkMuted
                        size: 26
                    }
                    KIcon {
                        anchors.centerIn: parent
                        size: 16
                        visible: Models.Account.signedIn && !root.accountReady
                        name: "lock"
                        color: KodosiTheme.inkMuted
                    }
                    StatusSign {
                        anchors.right: parent.right
                        anchors.top: parent.top
                        session: Models.Account.signedIn && (!root.accountReady || Models.Devices.requests.length > 0)
                            ? root.approvalSign : null
                        size: 9
                        backing: KodosiTheme.ground
                    }
                }
                onClicked: root.accountReady ? root.accountRequested() : Models.DesktopState.signInRequested()
            }
            SidebarMenu {
                anchors.horizontalCenter: parent.horizontalCenter
                opensRight: true
                selected: root.selection === "people" || root.selection === "settings"
                notesOffered: root.notesOffered
                onAboutRequested: root.aboutRequested()
                onNotesRequested: root.notesRequested()
                onMachinesRequested: root.machinesRequested()
                onResumeRequested: root.resumeRequested()
                onStartRequested: root.newTerminalRequested()
            }
        }
    }
}
