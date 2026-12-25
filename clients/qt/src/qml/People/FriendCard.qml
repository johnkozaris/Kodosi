pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import QtQuick.Layouts
import Kodosi.Models 1.0 as Models

/// A friend with the sessions that they share, and what to do when their identity changed.
Item {
    id: root

    required property var modelData
    readonly property bool changed: modelData.identityState === "changed"
    readonly property string fullName: modelData.displayName || modelData.handle
    readonly property var shared: Identity.sessions(Models.Sessions.ofFriend[modelData.userId] || [])
    property bool verifying: false

    signal removalAsked()

    implicitHeight: body.implicitHeight + 28

    Raised { anchors.fill: parent; radius: KodosiTheme.radiusXl }
    ColumnLayout {
        id: body

        anchors.left: parent.left
        anchors.right: parent.right
        anchors.top: parent.top
        anchors.margins: 14
        spacing: 12

        RowLayout {
            Layout.fillWidth: true
            spacing: 12

            PersonAvatar { name: root.fullName; key: root.modelData.userId; size: 44 }
            ColumnLayout {
                Layout.fillWidth: true
                spacing: 2

                PlainLabel { Layout.fillWidth: true; text: root.fullName; font.pixelSize: KodosiTheme.fontHeadline; font.weight: Font.DemiBold }
                RowLayout {
                    spacing: 6

                    Footnote { text: "@" + root.modelData.handle }
                    Tag { visible: root.modelData.verified === true && !root.changed; text: qsTr("Verified"); iconName: "verified.fill"; tone: Tag.Ready }
                    Tag { visible: root.changed; text: qsTr("Identity changed"); iconName: "exclaim"; tone: Tag.Caution }
                }
            }
            KIconButton {
                glyph: "more"
                Accessible.name: qsTr("Options for %1").arg(root.fullName)
                open: menu.opened
                onClicked: menu.toggle()

                KeyPopup {
                    id: menu

                    sourceComponent: KMenu {
                        KMenuItem {
                            text: qsTr("Verify…")
                            iconName: "verified"
                            enabled: root.changed || !root.modelData.verified
                            onTriggered: root.verifying = true
                        }
                        KMenuItem {
                            text: qsTr("Remove…")
                            iconName: "person-remove"
                            destructive: true
                            onTriggered: root.removalAsked()
                        }
                        KMenuItem {
                            text: qsTr("Block…")
                            iconName: "block"
                            destructive: true
                            onTriggered: Ask.block(root.modelData.handle, root.fullName)
                        }
                        KMenuItem {
                            text: qsTr("Report…")
                            iconName: "flag"
                            destructive: true
                            onTriggered: Ask.report(root.modelData.handle, root.fullName)
                        }
                    }
                }
            }
        }
        RowLayout {
            Layout.fillWidth: true
            visible: root.changed
            spacing: 8

            Footnote {
                text: root.modelData.inviteNeeded === true
                    ? qsTr("Their identity changed. Verify it with a new invite from them.")
                    : qsTr("Their identity changed. Trust it only if they told you so.")
                wraps: true
            }
            KButton {
                compact: true
                variant: KButton.Tinted
                visible: root.modelData.inviteNeeded !== true
                text: qsTr("Trust")

                onClicked: Models.People.trust(root.modelData.handle)
            }
            KButton {
                compact: true
                variant: KButton.Tinted
                visible: root.modelData.inviteNeeded === true && !root.verifying
                text: qsTr("Verify…")

                onClicked: root.verifying = true
            }
        }
        RowLayout {
            Layout.fillWidth: true
            visible: root.verifying
            spacing: 6

            KTextField {
                id: invite

                Accessible.name: qsTr("Invite of this friend")
                Layout.fillWidth: true
                placeholderText: qsTr("Paste the invite they sent you")
            }
            KButton {
                compact: true
                variant: KButton.Primary
                enabled: invite.text.trim().length > 0
                text: qsTr("Verify")

                onClicked: {
                    Models.People.verify(root.modelData.handle, invite.text);
                    root.verifying = false;
                }
            }
        }
        Flow {
            Layout.fillWidth: true
            visible: root.shared.length > 0
            spacing: 6

            Repeater {
                model: root.shared

                KKey {
                    id: chip

                    required property var modelData

                    height: 28
                    implicitWidth: row.implicitWidth + 18
                    radius: 14
                    Accessible.name: qsTr("Open %1").arg(modelData.name)
                    contentItem: Item {
                        RowLayout {
                            id: row

                            x: 6
                            anchors.verticalCenter: parent.verticalCenter
                            spacing: 6

                            AgentMark { program: chip.modelData.program || ""; size: 18; session: chip.modelData }
                            PlainLabel { text: chip.modelData.name; font.pixelSize: KodosiTheme.fontFootnote; font.weight: Font.Medium }
                        }
                    }
                    fill: KodosiTheme.alpha(KodosiTheme.ink, chip.hovered ? 0.1 : 0.06)
                    onClicked: Models.SessionOpener.activate(modelData.id)
                }
            }
        }
    }
}
