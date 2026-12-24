pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import QtQuick.Layouts
import Kodosi.Models 1.0 as Models

/// A session in the list of the sidebar.
KKey {
    id: root

    required property string sessionId
    required property bool selected
    required property bool sharedBy
    required property bool renaming
    required property bool lifted
    /// The list arranges itself. The signs appear without their motion then.
    required property bool instant
    required property Flickable view
    readonly property var session: Models.Sessions.of(sessionId).fields
    readonly property bool staged: Models.DesktopState.stagedSessionIds.indexOf(sessionId) >= 0
    readonly property var viewers: Identity.viewers(session)
    readonly property bool connected: session.connectionState === "local" || session.connectionState === "connected"
    readonly property bool unreachable: Identity.unreachable(session) && (session.away === true || !connected)
    readonly property string detail: unreachable || session.away ? qsTr("Offline")
        : session.activity || (connected ? "" : session.message || session.trouble || "")
    readonly property string summary: Models.DesktopSettings.summaryFirst && !unreachable ? session.summary || "" : ""
    readonly property bool signed: !!session.sign
    /// The keys take the place of what the row says at its end.
    readonly property bool offers: (rowHover.hovered || visualFocus) && !renaming

    signal renameEnded

    height: 38
    radius: KodosiTheme.radiusMd
    Accessible.name: session.name || ""
    Accessible.selected: selected

    contentItem: RowLayout {
        spacing: 9
        opacity: root.lifted ? 0.5 : 1

        AgentMark {
            Layout.leftMargin: 8
            program: root.session.program || ""
            size: 22
            asleep: !root.staged || !root.connected
            session: root.session
            instant: root.instant
            opacity: rowSpot.hidden ? 0 : 1

            Loader {
                anchors.right: parent.right
                anchors.bottom: parent.bottom
                anchors.rightMargin: -4
                anchors.bottomMargin: -4
                active: !!root.session.projectId
                    || (root.session.isOwner !== false && (root.session.sharedWith || []).length > 0)
                sourceComponent: ShareBadge {
                    project: root.session.projectId || ""
                    ring: root.selected ? KodosiTheme.raised : KodosiTheme.ground
                }
            }
            FoldSpot {
                id: rowSpot
                anchors.fill: parent
                key: "terminal:" + root.sessionId
                place: "row"
                session: root.session
                asleep: !root.staged || !root.connected
                view: root.view
            }
        }
        ColumnLayout {
            Layout.fillWidth: true
            spacing: 1
            visible: !root.renaming

            PlainLabel {
                Layout.fillWidth: true
                text: root.summary || root.session.name || ""
                color: root.selected || root.staged ? KodosiTheme.ink : KodosiTheme.inkMuted
                font.weight: root.selected ? Font.DemiBold : Font.Medium
            }
            SidebarCaption {
                Layout.fillWidth: true
                session: root.session
                words: root.summary.length > 0 ? root.session.name || "" : root.detail
                instant: root.instant
            }
        }
        Loader {
            Layout.fillWidth: true
            Layout.preferredHeight: 26
            active: root.renaming
            visible: active
            sourceComponent: RenameField {
                topPadding: 3
                bottomPadding: 3
                name: root.session.name || ""
                Accessible.name: qsTr("Session name")
                onNamed: name => Models.SessionActions.rename(root.sessionId, name)
                onEnded: root.renameEnded()
            }
        }
        Loader {
            active: root.viewers.length > 0 && !root.offers && !root.renaming
            visible: active
            sourceComponent: AvatarStack {
                userIds: root.viewers
                size: 15
                limit: 2
                ring: root.selected ? KodosiTheme.raised : KodosiTheme.ground
            }
        }
        HelperMarks {
            session: root.session
            visible: working && !root.offers
            instant: root.instant
        }
        StatusSign {
            session: root.session
            instant: root.instant
            visible: root.signed && !root.offers
        }
        Rectangle {
            Layout.rightMargin: 4
            implicitWidth: 6
            implicitHeight: 6
            radius: 3
            color: KodosiTheme.caution
            visible: !root.signed && root.session.troubled === true && !root.offers
        }
        Loader {
            active: root.sharedBy && !root.offers && !root.renaming
            visible: active
            sourceComponent: PersonAvatar {
                name: root.session.ownerName || ""
                key: root.session.ownerUserId || ""
                size: 15
                Accessible.name: qsTr("Shared by %1").arg(root.session.ownerName || "")
            }
        }
        Loader {
            active: root.offers
            visible: active
            sourceComponent: Row {
                KIconButton {
                    size: 24
                    glyph: "minimize"
                    visible: root.staged
                    Accessible.name: qsTr("Minimize")
                    onClicked: Models.DesktopState.minimize(root.sessionId)
                }
                KIconButton {
                    size: 24
                    glyph: "close"
                    destructive: true
                    enabled: root.session.canClose === true
                    Accessible.name: qsTr("Close session")
                    onClicked: Ask.close([root.sessionId])
                }
            }
        }
        Item {
            Layout.preferredWidth: 2
        }
    }
    background: Rectangle {
        visible: !root.lifted
        radius: KodosiTheme.radiusMd
        color: KodosiTheme.alpha(KodosiTheme.ink, !root.selected && (rowHover.hovered || root.visualFocus) ? 0.06 : 0)
    }

    HoverHandler { id: rowHover }
    SessionDragSource {
        anchors.fill: parent
        enabled: !root.renaming
        sessionId: root.sessionId
        inSidebar: true
    }
    Loader {
        anchors.fill: parent
        active: root.lifted
        sourceComponent: DropSlot {
            shown: true
            radius: KodosiTheme.radiusMd
        }
    }
}
