pragma ComponentBehavior: Bound
import Kodosi 1.0
import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts
import Kodosi.Models 1.0 as Models

KPopover {
    id: root

    property var session: ({})
    property var people: []
    readonly property var originalPeople: session.sharedWith || []
    property string projectId: ""
    readonly property string currentProjectId: session.projectId || ""
    readonly property bool accountReady: Models.Account.signedIn && Models.Devices.localDeviceEnrolled
    readonly property bool changed: projectId !== currentProjectId || !samePeople(people, originalPeople)
    readonly property var friends: visible ? Models.People.friends : []
    readonly property var projects: visible ? Models.Projects.projects : []
    readonly property bool canSave: accountReady && changed && validAudience() && !Models.SessionActions.busy
    readonly property var here: (session.connectedUsers || []).filter(user => user !== Models.Account.userId)
    readonly property string actionTitle: {
        if (projectId !== currentProjectId) {
            const target = projects.find(entry => entry.id === projectId)
            return target ? qsTr("Share with project %1").arg(target.name) : qsTr("Stop sharing")
        }
        if (!changed && (projectId.length > 0 || people.length > 0))
            return qsTr("Shared")
        if (people.length === 0)
            return originalPeople.length === 0 ? qsTr("Share") : qsTr("Stop sharing")
        if (people.length === 1)
            return qsTr("Share with %1").arg(Identity.personName(people[0]))
        return qsTr("Share with %1 people").arg(people.length)
    }

    function samePeople(a: var, b: var): bool {
        return a.slice().sort().join() === b.slice().sort().join();
    }
    function resetChoices(): void {
        people = originalPeople.slice();
        projectId = currentProjectId;
    }
    function openSession(id: string): void {
        session = Models.Sessions.presentationForSession(id);
        if (!session.isOwner)
            return;
        resetChoices();
        open();
    }
    function refresh(): bool {
        const live = Models.Sessions.presentationForSession(session.id);
        if (!live.isOwner || live.incarnationId !== session.incarnationId || live.ownerUserId !== session.ownerUserId
                || live.computerId !== session.computerId) {
            close();
            return false;
        }
        const same = live.projectId === currentProjectId && samePeople(live.sharedWith, originalPeople);
        session = live;
        if (!same)
            resetChoices();
        return same;
    }
    function validAudience(): bool {
        if (projectId !== currentProjectId)
            return !projectId || projects.some(p => p.id === projectId);
        return people.every(id => originalPeople.includes(id)
            || friends.some(p => p.userId === id && p.identityState !== "changed"));
    }
    onFriendsChanged: if (!validAudience()) resetChoices()
    onProjectsChanged: if (!validAudience()) resetChoices()

    function toggle(userId: string): void {
        const next = people.slice();
        const index = next.indexOf(userId);
        if (index >= 0)
            next.splice(index, 1);
        else
            next.push(userId);
        people = next;
    }
    function save(): void {
        if (!visible || !canSave || !refresh())
            return;
        const sent = projectId !== currentProjectId
            ? Models.SessionActions.attachProject(session.id, projectId)
            : Models.SessionActions.share(session.id, people, originalPeople);
        if (sent)
            close();
    }

    focus: true
    modal: true
    objectName: "panel.share"
    padding: 20
    parent: Overlay.overlay
    radius: KodosiTheme.radiusSheet
    elevation: 3
    width: Math.min(380, parent ? parent.width - 32 : 380)
    height: Math.min(implicitHeight, parent ? parent.height - 32 : implicitHeight)
    x: parent ? (parent.width - width) / 2 : 0
    y: parent ? (parent.height - height) / 2 : 0

    component Choices: Flickable {
        id: choices
        default property alias buttons: grid.data

        Layout.fillWidth: true
        Layout.fillHeight: true
        Layout.minimumHeight: Math.min(implicitHeight, 72)
        implicitHeight: Math.min(contentHeight, 220)
        contentHeight: grid.implicitHeight
        contentWidth: width
        interactive: contentHeight > height
        clip: true
        layer.enabled: interactive && GraphicsInfo.api === GraphicsInfo.Software
        boundsBehavior: Flickable.StopAtBounds
        ScrollBar.vertical: KScrollBar { prominent: choices.interactive }

        Flow {
            id: grid
            width: parent.width
            spacing: 6
        }
    }

    Connections {
        target: Models.Sessions
        enabled: root.visible
        function onModelReset() { root.refresh() }
    }
    contentItem: ColumnLayout {
        spacing: 18

        RowLayout {
            spacing: 11

            AgentMark { program: root.session.program || ""; account: root.session.programAccount ?? -1; size: 34 }
            ColumnLayout {
                Layout.fillWidth: true
                spacing: 2

                PlainLabel {
                    Layout.fillWidth: true
                    text: qsTr("Share %1").arg(root.session.name || "")
                    font.pixelSize: KodosiTheme.fontHeadline
                    font.weight: Font.DemiBold
                    elide: Text.ElideRight
                }
                RowLayout {
                    spacing: 5
                    KIcon { Layout.preferredWidth: KodosiTheme.scaled(11); Layout.preferredHeight: KodosiTheme.scaled(11); name: "lock"; solid: true }
                    PlainLabel { text: qsTr("Encrypted end to end"); color: KodosiTheme.inkMuted; font.pixelSize: KodosiTheme.fontCaption; font.weight: Font.Medium }
                }
            }
            KIconButton {
                glyph: "close"
                objectName: "sharing.close"
                Accessible.id: objectName
                Accessible.name: qsTr("Close")
                onClicked: root.close()
            }
        }
        RowLayout {
            visible: root.here.length > 0
            spacing: 8

            AvatarStack { userIds: root.here; size: 22; ring: KodosiTheme.lifted }
            PlainLabel { text: qsTr("Here now"); color: KodosiTheme.inkMuted; font.pixelSize: KodosiTheme.fontFootnote }
        }
        KButton {
            Layout.fillWidth: true
            visible: !root.accountReady
            variant: KButton.Primary
            text: Models.Account.signedIn ? qsTr("Approve this device") : qsTr("Sign in")
            onClicked: {
                root.close();
                Models.DesktopState.signInRequested();
            }
        }
        ColumnLayout {
            Layout.fillWidth: true
            visible: root.accountReady && root.projects.length > 0
            spacing: 8

            PlainLabel { text: qsTr("A project"); color: KodosiTheme.inkFaint; font.pixelSize: KodosiTheme.fontCaption; font.weight: Font.Medium }
            Choices {
                id: projectChoices
                Repeater {
                    model: root.projects

                    AbstractButton {
                        id: chip

                        required property var modelData
                        readonly property bool selected: root.projectId === modelData.id

                        height: KodosiTheme.scaled(28)
                        implicitWidth: chipRow.implicitWidth + 16
                        scale: pressed ? 0.96 : 1
                        objectName: "sharing.project." + modelData.id
                        Accessible.id: objectName
                        Accessible.name: modelData.name
                        Accessible.checkable: true
                        Accessible.checked: selected
                        onVisualFocusChanged: if (visualFocus) projectChoices.positionViewAtChild(chip, Flickable.Contain)
                        contentItem: Item {
                            RowLayout {
                                id: chipRow
                                x: 5
                                anchors.verticalCenter: parent.verticalCenter
                                spacing: 7
                                ProjectSigil { key: chip.modelData.id; size: 18 }
                                PlainLabel { text: chip.modelData.name; color: chip.selected ? KodosiTheme.ink : KodosiTheme.inkMuted; font.pixelSize: KodosiTheme.fontFootnote; font.weight: Font.Medium }
                                KIcon { visible: chip.selected; Layout.preferredWidth: KodosiTheme.scaled(12); Layout.preferredHeight: KodosiTheme.scaled(12); name: "check"; color: KodosiTheme.accentStrong }
                            }
                        }
                        background: Item {
                            Raised {
                                anchors.fill: parent
                                visible: chip.selected
                                radius: height / 2
                                fill: KodosiTheme.lifted
                            }
                            Well {
                                anchors.fill: parent
                                visible: !chip.selected
                                radius: height / 2
                            }
                        }
                        onClicked: {
                            root.projectId = selected ? "" : modelData.id;
                            root.people = root.originalPeople.slice();
                        }

                        KFocusIndicator { active: chip.visualFocus }
                    }
                }
            }
        }
        ColumnLayout {
            Layout.fillWidth: true
            visible: root.accountReady && root.projectId.length === 0 && root.currentProjectId.length === 0
            spacing: 8

            PlainLabel { text: qsTr("Friends"); color: KodosiTheme.inkFaint; font.pixelSize: KodosiTheme.fontCaption; font.weight: Font.Medium }
            KButton {
                visible: root.friends.length === 0
                iconName: "share"
                text: qsTr("Add a friend")
                onClicked: { root.close(); Models.DesktopState.activeView = Models.DesktopState.People; }
            }
            Choices {
                id: friendChoices
                Repeater {
                    model: root.friends

                    AbstractButton {
                        id: friend

                        required property var modelData
                        readonly property bool selected: root.people.indexOf(modelData.userId) >= 0
                        readonly property bool blocked: modelData.identityState === "changed" && !selected
                        readonly property string fullName: modelData.displayName || modelData.handle
                        readonly property string label: fullName + " (@" + modelData.handle + ")"
                        readonly property string blockedNote: qsTr("Their identity changed. Trust them in Friends first.")

                        width: 62
                        height: 66
                        enabled: !blocked
                        opacity: blocked ? 0.45 : 1
                        scale: pressed ? 0.95 : 1
                        objectName: "sharing.friend." + modelData.userId
                        Accessible.id: objectName
                        Accessible.name: label
                        Accessible.description: blocked ? blockedNote : ""
                        Accessible.checkable: true
                        Accessible.checked: selected
                        onVisualFocusChanged: if (visualFocus) friendChoices.positionViewAtChild(friend, Flickable.Contain)
                        ToolTip.visible: hovered
                        ToolTip.text: blocked ? blockedNote : label
                        ToolTip.delay: Tip.delay
                        hoverEnabled: true
                        contentItem: Item {
                            Rectangle {
                                anchors.centerIn: avatar
                                width: 48
                                height: 48
                                radius: 24
                                color: "transparent"
                                border.width: 2.5
                                border.color: KodosiTheme.accent
                                visible: friend.selected
                            }
                            PersonAvatar { id: avatar; anchors.horizontalCenter: parent.horizontalCenter; y: 4; name: friend.fullName; key: friend.modelData.userId; size: 40 }
                            Rectangle {
                                visible: friend.selected
                                x: avatar.x + 28
                                y: avatar.y + 28
                                width: 16
                                height: 16
                                radius: 8
                                color: KodosiTheme.accent
                                border.width: 2
                                border.color: KodosiTheme.lifted
                                KIcon { anchors.centerIn: parent; width: 10; height: 10; name: "check"; color: KodosiTheme.accentInk }
                            }
                            PlainLabel {
                                anchors.horizontalCenter: parent.horizontalCenter
                                anchors.bottom: parent.bottom
                                width: parent.width
                                horizontalAlignment: Text.AlignHCenter
                                text: Identity.firstName(friend.fullName)
                                color: friend.selected ? KodosiTheme.ink : KodosiTheme.inkMuted
                                font.pixelSize: KodosiTheme.fontCaption
                                font.weight: Font.Medium
                                elide: Text.ElideRight
                            }
                        }
                        onClicked: root.toggle(modelData.userId)

                        KFocusIndicator { active: friend.visualFocus }
                    }
                }
            }
        }
        KButton {
            Layout.fillWidth: true
            visible: root.accountReady
            variant: KButton.Primary
            large: true
            text: root.actionTitle
            enabled: root.canSave
            objectName: "sharing.save"
            Accessible.id: objectName
            onClicked: root.save()
        }
        PlainLabel {
            Layout.fillWidth: true
            visible: root.accountReady
            text: qsTr("Everyone you share with gets full control of this session.")
            color: KodosiTheme.inkFaint
            font.pixelSize: KodosiTheme.fontCaption
            wrapMode: Text.WordWrap
        }
    }
}
