pragma ComponentBehavior: Bound
pragma Translator: "ProjectContent"

import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts
import Kodosi 1.0
import Kodosi.Models 1.0 as Models

/// The name of the project, its sections and its people.
RowLayout {
    id: root

    required property bool narrow
    /// Kodosi just got what the person reported.
    required property bool reported
    readonly property var presentation: Models.Projects.presentation
    readonly property var project: Models.Projects.selectedProject
    readonly property var content: Models.Projects.content
    readonly property var sessionIds: Models.Projects.sessionIds
    readonly property var tasks: content.tasks || []
    readonly property int doneTasks: tasks.filter(task => task.closed).length
    readonly property var fresh: presentation.fresh || []
    readonly property int unread: presentation.unread || 0
    readonly property bool conversation: presentation.conversation !== false
    readonly property bool owner: project.ownerUserId === Models.Account.userId
    property bool renaming: false

    signal blockAsked(string handle, string name)
    signal reportAsked(string handle, string name)

    spacing: 10

    ProjectSigil { key: Models.Projects.selectedProjectId; size: 32 }
    ColumnLayout {
        Layout.fillWidth: true
        Layout.maximumWidth: 260
        spacing: 1

        PlainLabel {
            Layout.fillWidth: true
            visible: !root.renaming
            text: root.project.name || ""
            font.pixelSize: KodosiTheme.fontHeadline
            font.weight: Font.DemiBold

            TapHandler {
                enabled: root.owner
                onDoubleTapped: root.renaming = true
            }
        }
        RenameField {
            Layout.fillWidth: true
            Layout.preferredHeight: 24
            visible: root.renaming
            topPadding: 2
            bottomPadding: 2
            font.weight: Font.DemiBold
            name: root.project.name || ""
            Accessible.name: qsTr("Project name")
            onNamed: name => Models.Projects.rename(name)
            onEnded: root.renaming = false
        }
        RowLayout {
            spacing: 5
            visible: !root.renaming
            KIcon { size: KodosiTheme.scaled(10); name: "lock"; solid: true; color: KodosiTheme.inkFaint }
            RollingText {
                Layout.fillWidth: true
                text: qsTr("%n people", "", Models.Projects.members.length) + " · " + qsTr("%n sessions", "", root.sessionIds.length)
                color: KodosiTheme.inkMuted
                font.pixelSize: KodosiTheme.fontCaption
                elide: Text.ElideRight
            }
        }
    }
    Item { Layout.fillWidth: true }
    SegmentedPill {
        warm: true
        terse: root.narrow
        currentValue: root.presentation.section || 0
        options: [
            { value: 0, label: qsTr("Sessions"), icon: "terminal", count: root.sessionIds.length },
            { value: 1, label: qsTr("Tasks"), count: root.tasks.length - root.doneTasks, progress: root.tasks.length > 0 ? root.doneTasks / root.tasks.length : 0,
                fresh: root.fresh.indexOf(1) >= 0 },
            { value: 2, label: qsTr("Repositories"), icon: "repository", count: (root.content.repositories || []).length,
                fresh: root.fresh.indexOf(2) >= 0 }
        ]
        onActivated: value => {
            Models.Projects.setPresentation("section", value);
            if (root.narrow)
                Models.Projects.setPresentation("conversation", false);
        }
    }
    Item {
        Layout.fillWidth: true

        ReportReceived {
            anchors.right: parent.right
            anchors.verticalCenter: parent.verticalCenter
            shown: root.reported
        }
    }
    KIconButton {
        id: failureKey

        glyph: "warning"
        glyphColor: KodosiTheme.caution
        visible: !!root.presentation.failure
        Accessible.name: qsTr("Project action failed")
        onClicked: failure.open()

        KPopover {
            id: failure

            x: failureKey.width - width
            y: failureKey.height + 8
            transformOrigin: Popup.TopRight
            width: 320
            padding: 16
            contentItem: ColumnLayout {
                spacing: 12
                KReadOnlyText { Layout.fillWidth: true; text: root.presentation.failure || "" }
                KButton { text: qsTr("Try again"); compact: true; onClicked: { Models.Projects.act({ type: "read" }); failure.close(); } }
            }
        }
    }
    ProjectPeople {
        owner: root.owner
        onBlockAsked: (handle, name) => root.blockAsked(handle, name)
        onReportAsked: (handle, name) => root.reportAsked(handle, name)
    }
    KIconButton {
        visible: root.conversation
        glyph: "chats"
        size: 30
        active: true
        Accessible.name: qsTr("Hide chat")
        onClicked: Models.Projects.setPresentation("conversation", false)
    }
    KKey {
        id: conversationKey

        readonly property var last: (root.content.messages || []).slice(-1)[0] || null
        readonly property var terminal: last && last.terminalId ? Models.Sessions.presentationForSession(last.terminalId) : ({})

        visible: !root.conversation
        implicitHeight: 30
        implicitWidth: keyRow.implicitWidth + (root.unread > 0 ? 14 : 10)
        radius: height / 2
        give: 0.96
        Accessible.name: qsTr("Show chat")
        Accessible.description: root.unread > 0 ? qsTr("%n new messages", "", root.unread) : ""
        background: Raised {
            radius: height / 2
            fill: conversationKey.hovered ? KodosiTheme.lifted : KodosiTheme.raised
            elevation: conversationKey.hovered ? 2 : 1
        }
        contentItem: Item {
            RowLayout {
                id: keyRow
                x: 5
                anchors.verticalCenter: parent.verticalCenter
                spacing: 6

                AgentMark {
                    visible: !!conversationKey.terminal.id
                    program: conversationKey.terminal.program || ""
                    session: conversationKey.terminal
                    size: 20
                }
                PersonAvatar {
                    visible: !!conversationKey.last && !conversationKey.terminal.id
                    name: conversationKey.last ? conversationKey.last.agent || conversationKey.last.authorName || "" : ""
                    key: conversationKey.last ? conversationKey.last.authorId || "" : ""
                    isSelf: !!conversationKey.last && !conversationKey.last.agent && conversationKey.last.authorId === Models.Account.userId
                    size: 20
                }
                KIcon {
                    visible: !conversationKey.last
                    Layout.preferredWidth: 20
                    Layout.preferredHeight: 14
                    name: "chats"
                    color: KodosiTheme.inkMuted
                }
                RollingText {
                    visible: root.unread > 0
                    text: String(root.unread)
                    color: KodosiTheme.accentStrong
                    font.pixelSize: KodosiTheme.fontCaption
                    font.weight: Font.DemiBold
                }
            }
        }
        onClicked: Models.Projects.setPresentation("conversation", true)
    }
    KIconButton {
        id: optionsButton
        glyph: "more"
        size: 30
        open: options.visible
        Accessible.name: qsTr("Project options")
        onClicked: options.visible ? options.close() : options.open()

        KMenu {
            id: options
            x: optionsButton.width - width
            y: optionsButton.height + 4
            minimumWidth: 224
            closePolicy: Popup.CloseOnEscape | Popup.CloseOnPressOutsideParent
            transformOrigin: Popup.TopRight
            KMenuItem { text: qsTr("Rename"); iconName: "edit"; enabled: root.owner; onTriggered: root.renaming = true }
            KMenuItem { text: qsTr("Copy agent instructions"); iconName: "agent"; onTriggered: Models.Projects.copyAgentInstructions() }
            KMenuItem { text: qsTr("Refresh"); iconName: "refresh"; onTriggered: Models.Projects.act({ type: "read" }) }
            KMenuSeparator {}
            KMenuItem { text: root.owner ? qsTr("Delete project…") : qsTr("Leave project…"); iconName: root.owner ? "trash" : "leave"; destructive: true; onTriggered: remove.open() }
        }
    }

    KDialog {
        id: remove
        destructive: true
        title: root.owner ? qsTr("Delete %1?").arg(root.project.name || "") : qsTr("Leave %1?").arg(root.project.name || "")
        standardButtons: Dialog.Ok | Dialog.Cancel
        onOpened: standardButton(Dialog.Ok).text = root.owner ? qsTr("Delete") : qsTr("Leave")
        onAccepted: root.owner ? Models.Projects.remove() : Models.Projects.leave()

        PlainLabel {
            width: 340
            color: KodosiTheme.inkMuted
            wraps: true
            text: root.owner ? qsTr("Kodosi deletes the chat and tasks for everyone. The sessions keep running.") : qsTr("You lose its sessions, chat and tasks.")
        }
    }
}
