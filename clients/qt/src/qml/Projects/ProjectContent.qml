pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Layouts
import Kodosi 1.0
import Kodosi.Models 1.0 as Models

Item {
    id: root

    readonly property Models.ProjectPage page: Models.Projects.page
    readonly property var project: Models.Projects.selectedProject
    readonly property bool narrow: width < 720
    readonly property bool loaded: !!Models.Projects.content.projectId
    readonly property real sheetWidth: Math.max(300, Math.min(540, page.chatWidth))

    ColumnLayout {
        anchors.fill: parent
        spacing: 0

        ProjectHeader {
            Layout.fillWidth: true
            Layout.preferredHeight: KodosiTheme.headerHeight
            Layout.leftMargin: 14
            Layout.rightMargin: 10
            narrow: root.narrow
        }
        Item {
            Layout.fillWidth: true
            Layout.fillHeight: true

            Item {
                anchors.top: parent.top
                anchors.bottom: parent.bottom
                anchors.left: parent.left
                width: root.narrow ? parent.width : parent.width - (root.page.showsChat ? root.sheetWidth + 8 : 0)
                visible: !root.narrow || !root.page.showsChat

                SessionDropArea {
                    anchors.fill: parent
                    anchors.margins: 6
                    z: 2
                    radius: KodosiTheme.radiusXl
                    label: qsTr("Share with project %1").arg(root.project.name || "")
                    onSessionDropped: id => Models.SessionActions.dropOnProject(id, Models.Projects.selectedProjectId)
                }

                StackLayout {
                    anchors.fill: parent
                    currentIndex: root.page.section

                    ProjectSessions {
                        open: root.visible && root.page.section === Models.ProjectPage.Sessions
                    }
                    Item {
                        ProjectSkeleton { anchors.fill: parent; visible: !root.loaded && root.page.failure.length === 0 }
                        ProjectTasks { anchors.fill: parent; visible: root.loaded }
                    }
                    Item {
                        ProjectSkeleton { anchors.fill: parent; visible: !root.loaded && root.page.failure.length === 0 }
                        ProjectRepositories { anchors.fill: parent; visible: root.loaded }
                    }
                }
                EmptyState {
                    anchors.centerIn: parent
                    width: Math.min(340, parent.width - 40)
                    visible: !root.loaded && root.page.failure.length > 0 && root.page.section !== Models.ProjectPage.Sessions
                    title: qsTr("The project did not load")
                    message: root.page.failure

                    KButton { text: qsTr("Try again"); iconName: "refresh"; variant: KButton.Primary; onClicked: Models.Projects.act({ type: "read" }) }
                }
            }
            Item {
                anchors.top: parent.top
                anchors.bottom: parent.bottom
                anchors.bottomMargin: 6
                anchors.right: parent.right
                anchors.rightMargin: root.page.showsChat ? 6 : -(width + 20)
                width: root.narrow ? parent.width - 12 : root.sheetWidth
                visible: anchors.rightMargin > -(width + 20)

                Behavior on anchors.rightMargin { NumberAnimation { duration: KodosiTheme.motionSpring; easing.type: Easing.OutCubic } }

                Raised { anchors.fill: parent; radius: KodosiTheme.radiusXl; fill: KodosiTheme.sheet; elevation: 2 }
                ProjectConversation {
                    anchors.fill: parent
                    onTerminalRequested: id => {
                        root.page.section = Models.ProjectPage.Sessions;
                        Models.SessionOpener.activateInProject(id);
                        if (root.narrow)
                            root.page.showsChat = false;
                    }
                }
                MouseArea {
                    visible: !root.narrow
                    anchors.top: parent.top
                    anchors.bottom: parent.bottom
                    anchors.left: parent.left
                    anchors.leftMargin: -5
                    width: 10
                    cursorShape: Qt.SizeHorCursor
                    preventStealing: true
                    property real startX: 0
                    property real startWidth: 0
                    Accessible.role: Accessible.Slider
                    Accessible.name: qsTr("Resize chat")
                    onPressed: mouse => { startX = mapToItem(root, mouse.x, 0).x; startWidth = root.sheetWidth; }
                    onPositionChanged: mouse => {
                        if (pressed)
                            root.page.chatWidth = Math.max(300, Math.min(540, startWidth + startX - mapToItem(root, mouse.x, 0).x));
                    }
                }
            }
        }
    }
}
