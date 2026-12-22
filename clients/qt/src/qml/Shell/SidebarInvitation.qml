pragma ComponentBehavior: Bound
pragma Translator: "Sidebar"

import Kodosi 1.0
import QtQuick
import QtQuick.Layouts
import Kodosi.Models 1.0 as Models

/// Someone asks you to join a project.
Item {
    id: root

    required property var entry

    height: column.implicitHeight + 24

    Rectangle {
        anchors.fill: parent
        anchors.topMargin: 2
        anchors.bottomMargin: 2
        radius: KodosiTheme.radiusLg
        color: KodosiTheme.alpha(KodosiTheme.accentSoft, 0.55)
        border.width: 1
        border.color: KodosiTheme.alpha(KodosiTheme.accent, 0.45)
    }
    ColumnLayout {
        id: column
        x: 10
        y: 12
        width: parent.width - 20
        spacing: 8

        RowLayout {
            spacing: 9
            ProjectSigil { key: root.entry.projectId || ""; size: 22 }
            ColumnLayout {
                Layout.fillWidth: true
                spacing: 1

                PlainLabel {
                    Layout.fillWidth: true
                    text: root.entry.projectName || ""
                    font.weight: Font.DemiBold
                    elide: Text.ElideRight
                }
                PlainLabel {
                    Layout.fillWidth: true
                    visible: !!root.entry.inviterName
                    text: qsTr("%1 invited you").arg(root.entry.inviterName || "")
                    color: KodosiTheme.inkMuted
                    font.pixelSize: KodosiTheme.fontCaption
                    elide: Text.ElideRight
                }
            }
        }
        RowLayout {
            spacing: 6
            KButton {
                compact: true
                variant: KButton.Primary
                text: qsTr("Join")
                objectName: "sidebar.invitation.accept." + root.entry.id
                onClicked: Models.Projects.acceptInvitation(root.entry.id)
            }
            KButton {
                compact: true
                variant: KButton.Ghost
                text: qsTr("Not now")
                objectName: "sidebar.invitation.decline." + root.entry.id
                onClicked: Models.Projects.declineInvitation(root.entry.id)
            }
        }
    }
}
