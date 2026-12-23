pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Layouts
import Kodosi 1.0
import Kodosi.Models 1.0 as Models

Item {
    id: root

    readonly property var presentation: Models.Projects.presentation
    readonly property var project: Models.Projects.selectedProject
    readonly property int section: presentation.section || 0
    readonly property bool conversation: presentation.conversation !== false
    readonly property bool narrow: width < 720
    readonly property bool loaded: !!Models.Projects.content.projectId
    readonly property real sheetWidth: Math.max(300, Math.min(540, presentation.conversationWidth || 372))

    signal inspectSessionRequested(string sessionId)
    signal shareSessionRequested(string sessionId)
    signal newTerminalRequested(string projectId)

    ColumnLayout {
        anchors.fill: parent
        spacing: 0

        ProjectHeader {
            Layout.fillWidth: true
            Layout.preferredHeight: KodosiTheme.headerHeight
            Layout.leftMargin: 14
            Layout.rightMargin: 10
            narrow: root.narrow
            reported: reportPerson.received
            onBlockAsked: (handle, name) => blockPerson.ask(handle, name)
            onReportAsked: (handle, name) => reportPerson.ask(handle, name)
        }
        Item {
            Layout.fillWidth: true
            Layout.fillHeight: true

            Item {
                anchors.top: parent.top
                anchors.bottom: parent.bottom
                anchors.left: parent.left
                width: root.narrow ? parent.width : parent.width - (root.conversation ? root.sheetWidth + 8 : 0)
                visible: !root.narrow || !root.conversation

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
                    currentIndex: root.section

                    ProjectSessions {
                        open: root.visible && root.section === 0
                        onInspectSessionRequested: id => root.inspectSessionRequested(id)
                        onShareSessionRequested: id => root.shareSessionRequested(id)
                        onNewTerminalRequested: projectId => root.newTerminalRequested(projectId)
                    }
                    Item {
                        ProjectSkeleton { anchors.fill: parent; visible: !root.loaded && !root.presentation.failure }
                        ProjectTasks { anchors.fill: parent; visible: root.loaded }
                    }
                    Item {
                        ProjectSkeleton { anchors.fill: parent; visible: !root.loaded && !root.presentation.failure }
                        ProjectRepositories { anchors.fill: parent; visible: root.loaded }
                    }
                }
                EmptyState {
                    anchors.centerIn: parent
                    width: Math.min(340, parent.width - 40)
                    visible: !root.loaded && !!root.presentation.failure && root.section !== 0
                    title: qsTr("The project did not load")
                    message: root.presentation.failure || ""

                    KButton { text: qsTr("Try again"); iconName: "refresh"; variant: KButton.Primary; onClicked: Models.Projects.act({ type: "read" }) }
                }
            }
            Item {
                anchors.top: parent.top
                anchors.bottom: parent.bottom
                anchors.bottomMargin: 6
                anchors.right: parent.right
                anchors.rightMargin: root.conversation ? 6 : -(width + 20)
                width: root.narrow ? parent.width - 12 : root.sheetWidth
                visible: anchors.rightMargin > -(width + 20)

                Behavior on anchors.rightMargin { NumberAnimation { duration: KodosiTheme.motionSpring; easing.type: Easing.OutCubic } }

                Raised { anchors.fill: parent; radius: KodosiTheme.radiusXl; fill: KodosiTheme.sheet; elevation: 2 }
                ProjectConversation {
                    anchors.fill: parent
                    onBlockAsked: (handle, name) => blockPerson.ask(handle, name)
                    onReportAsked: (handle, name) => reportPerson.ask(handle, name)
                    onTerminalRequested: id => {
                        Models.Projects.setPresentation("section", 0);
                        Models.SessionActions.activateInProject(id);
                        if (root.narrow)
                            Models.Projects.setPresentation("conversation", false);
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
                            Models.Projects.setPresentation("conversationWidth", Math.max(300, Math.min(540, startWidth + startX - mapToItem(root, mouse.x, 0).x)));
                    }
                }
            }
        }
    }
    BlockPersonDialog { id: blockPerson }
    ReportPersonDialog { id: reportPerson }
}
