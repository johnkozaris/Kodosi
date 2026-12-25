pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Layouts
import Kodosi 1.0
import Kodosi.Models 1.0 as Models

/// Who is in the project, and whom its owner can invite.
KKey {
    id: root

    required property bool owner
    readonly property var members: Models.Projects.members
    /// Whom the person invited since they opened this.
    property var invited: []

    implicitWidth: avatars.implicitWidth + 8
    implicitHeight: 30
    radius: 15
    Accessible.name: qsTr("Project members")
    contentItem: Item {
        AvatarStack {
            id: avatars
            anchors.centerIn: parent
            userIds: root.members.map(member => member.userId)
            size: 24
            ring: KodosiTheme.surface
        }
    }
    fill: KodosiTheme.alpha(KodosiTheme.ink, root.hovered ? 0.07 : 0)
    onClicked: {
        invited = [];
        people.toggle();
    }

    Connections {
        function onInvited(userId: string): void {
            root.invited = root.invited.concat(userId);
        }

        target: Models.Projects
    }
    KeyPopup {
        id: people
        trailing: true
        gap: 8
        sourceComponent: KPopover {
            focus: true
            width: 300
            padding: 14
            contentItem: ColumnLayout {
                spacing: 10

                Caption { text: qsTr("In this project"); font.weight: Font.Medium }
                Repeater {
                    model: root.members

                    ProjectMember {
                        Layout.fillWidth: true
                        owner: root.owner
                        onRemovalAsked: {
                            people.close();
                            removal.ask(modelData.userId, fullName);
                        }
                        onBlockAsked: {
                            people.close();
                            Ask.block(modelData.handle, fullName);
                        }
                        onReportAsked: {
                            people.close();
                            Ask.report(modelData.handle, fullName);
                        }
                    }
                }
                Caption { visible: root.owner; Layout.topMargin: 4; text: qsTr("Invite"); font.weight: Font.Medium }
                Repeater {
                    model: root.owner ? Models.People.friends.filter(friend => !root.members.some(member => member.userId === friend.userId)) : []
                    delegate: RowLayout {
                        id: candidate
                        required property var modelData
                        readonly property string fullName: modelData.displayName || modelData.handle
                        Layout.fillWidth: true
                        spacing: 10

                        PersonAvatar { name: candidate.fullName; key: candidate.modelData.userId; size: 28 }
                        PlainLabel { Layout.fillWidth: true; text: candidate.fullName; font.weight: Font.Medium }
                        KButton {
                            readonly property bool sent: root.invited.includes(candidate.modelData.userId)

                            compact: true
                            variant: sent ? KButton.Ghost : KButton.Tinted
                            text: sent ? qsTr("Invited") : qsTr("Invite")
                            enabled: !sent && !Models.Projects.inviting
                            onClicked: Models.Projects.invite(candidate.modelData.userId)
                        }
                    }
                }
                KButton {
                    Layout.fillWidth: true
                    visible: root.owner
                    variant: KButton.Ghost
                    iconName: "person-add"
                    text: qsTr("Add friends")
                    onClicked: { people.close(); Models.Workbench.page = Models.Workbench.People; }
                }
            }
        }
    }
    Later {
        id: removal

        property string userId: ""
        property string fullName: ""

        function ask(id: string, name: string): void {
            userId = id;
            fullName = name;
            (made() as Question).open();
        }

        sourceComponent: Question {
            destructive: true
            title: qsTr("Remove %1?").arg(removal.fullName)
            message: qsTr("They lose its sessions and conversation until you invite them again.")
            action: qsTr("Remove from project")

            onAccepted: Models.Projects.removeMember(removal.userId)
        }
    }
}
