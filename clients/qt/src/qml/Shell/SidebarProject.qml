pragma ComponentBehavior: Bound
pragma Translator: "Sidebar"

import Kodosi 1.0
import QtQuick
import QtQuick.Layouts
import Kodosi.Models 1.0 as Models

/// A project in the list of the sidebar.
KKey {
    id: root

    required property var entry
    required property bool selected
    /// Whether one of its sessions asks for something or works.
    required property var work
    required property var approvalSign
    required property Flickable view
    readonly property bool unread: Models.Projects.unreadProjects.indexOf(entry.id) >= 0

    height: 34
    radius: KodosiTheme.radiusMd
    objectName: "sidebar.project." + entry.id
    Accessible.name: entry.name || ""
    Accessible.description: unread ? qsTr("New messages") : ""
    Accessible.selected: selected

    contentItem: RowLayout {
        spacing: 9

        ProjectSigil {
            Layout.leftMargin: 8
            key: root.entry.id || ""
            size: 22
            opacity: projectSpot.hidden ? 0 : 1

            FoldSpot {
                id: projectSpot
                anchors.fill: parent
                key: "project:" + (root.entry.id || "")
                place: "row"
                sigil: root.entry.id || ""
                view: root.view
            }
        }
        PlainLabel {
            Layout.fillWidth: true
            text: root.entry.name || ""
            color: root.selected || root.hovered || root.unread ? KodosiTheme.ink : KodosiTheme.inkMuted
            font.weight: root.selected || root.unread ? Font.DemiBold : Font.Medium
            elide: Text.ElideRight
        }
        NewDot {
            Layout.rightMargin: 12
            visible: root.unread
        }
        StatusSign {
            Layout.rightMargin: 8
            visible: !root.unread && root.work.asks
            session: root.approvalSign
        }
        BreathingDot {
            Layout.rightMargin: 13
            visible: !root.unread && !root.work.asks && root.work.working
            size: 6
            color: KodosiTheme.glowOrange
        }
    }
    background: Rectangle {
        radius: KodosiTheme.radiusMd
        color: KodosiTheme.alpha(KodosiTheme.ink, !root.selected && (root.hovered || root.visualFocus) ? 0.06 : 0)
    }

    SessionDropArea {
        anchors.fill: parent
        objectName: root.objectName + ".drop"
        onSessionDropped: id => Models.SessionActions.dropOnProject(id, root.entry.id)
    }
}
