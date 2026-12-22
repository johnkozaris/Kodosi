pragma ComponentBehavior: Bound
pragma Translator: "Sidebar"

import Kodosi 1.0
import QtQuick
import QtQuick.Layouts
import Kodosi.Models 1.0 as Models

/// A session in the list of the sidebar.
KKey {
    id: root

    required property var session
    required property bool selected
    required property bool sharedBy
    required property bool renaming
    required property bool lifted
    /// The list arranges itself. The signs appear without their motion then.
    required property bool instant
    required property Flickable view
    readonly property string sessionId: session.id || ""
    readonly property bool staged: Models.DesktopState.stagedSessionIds.indexOf(sessionId) >= 0
    readonly property bool unseen: Models.Sessions.unseen.indexOf(sessionId) >= 0
    readonly property var viewers: Identity.viewers(session)
    readonly property bool connected: session.connectionState === "local" || session.connectionState === "connected"
    readonly property bool unreachable: Identity.unreachable(session) && (session.away === true || !connected)
    readonly property string detail: unreachable ? qsTr("Offline") : session.away ? session.trouble
        : session.activity || (connected ? "" : session.message || session.trouble || "")
    readonly property string summary: Models.DesktopSettings.summaryFirst && !unreachable ? session.summary || "" : ""
    readonly property bool signed: sign.form.length > 0

    signal renameEnded
    signal closeRequested

    height: 38
    radius: KodosiTheme.radiusMd
    objectName: "sidebar.session." + sessionId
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

            ShareBadge {
                anchors.right: parent.right
                anchors.bottom: parent.bottom
                anchors.rightMargin: -4
                anchors.bottomMargin: -4
                visible: !!root.session.projectId
                    || (root.session.isOwner !== false && (root.session.sharedWith || []).length > 0)
                project: root.session.projectId || ""
                ring: root.selected ? KodosiTheme.raised : KodosiTheme.ground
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
                elide: Text.ElideRight
            }
            Item {
                id: caption

                readonly property bool shown: place.shown || activity.shown

                Layout.fillWidth: true
                implicitHeight: Math.max(place.implicitHeight, activity.implicitHeight)
                visible: shown

                SessionPlace {
                    id: place
                    width: Math.min(implicitWidth, activity.shown ? caption.width * 0.6 : caption.width)
                    height: caption.height
                    session: root.session
                    color: KodosiTheme.inkFaint
                }
                PlainLabel {
                    id: dot
                    x: place.width + 4
                    anchors.verticalCenter: parent.verticalCenter
                    visible: place.shown && activity.shown
                    text: "\u00b7"
                    color: KodosiTheme.inkFaint
                    font.pixelSize: KodosiTheme.fontCaption
                }
                ActivityLine {
                    id: activity
                    x: place.shown ? dot.x + dot.implicitWidth + 4 : 0
                    width: Math.max(0, caption.width - x)
                    height: caption.height
                    session: root.session
                    words: root.summary.length > 0 ? root.session.name || "" : root.detail
                    color: KodosiTheme.inkFaint
                    pixelSize: KodosiTheme.fontCaption
                    instant: root.instant
                }
            }
        }
        KTextField {
            Layout.fillWidth: true
            Layout.preferredHeight: 26
            visible: root.renaming
            topPadding: 3
            bottomPadding: 3
            leftPadding: 8
            objectName: root.objectName + ".name"
            Accessible.name: qsTr("Session name")
            onVisibleChanged: {
                if (visible) {
                    text = root.session.name || ""
                    forceActiveFocus()
                    selectAll()
                }
            }
            onAccepted: {
                Models.SessionActions.rename(root.sessionId, text)
                root.renameEnded()
            }
            onActiveFocusChanged: {
                if (!activeFocus && root.renaming)
                    root.renameEnded()
            }
            Keys.onEscapePressed: root.renameEnded()
        }
        AvatarStack {
            visible: root.viewers.length > 0 && !actions.visible && !root.renaming
            userIds: root.viewers
            size: 15
            limit: 2
            ring: root.selected ? KodosiTheme.raised : KodosiTheme.ground
        }
        HelperMarks {
            session: root.session
            visible: working && !actions.visible
            instant: root.instant
        }
        StatusSign {
            id: sign
            session: root.session
            unseen: root.unseen
            instant: root.instant
            visible: form.length > 0 && !actions.visible
        }
        Rectangle {
            Layout.rightMargin: 4
            implicitWidth: 6
            implicitHeight: 6
            radius: 3
            color: KodosiTheme.caution
            visible: !root.signed && root.session.troubled === true && !actions.visible
        }
        PersonAvatar {
            visible: root.sharedBy && !actions.visible && !root.renaming
            name: root.session.ownerName || ""
            key: root.session.ownerUserId || ""
            size: 15
            Accessible.name: qsTr("Shared by %1").arg(root.session.ownerName || "")
        }
        Row {
            id: actions
            visible: (rowHover.hovered || root.visualFocus) && !root.renaming
            spacing: 0

            KIconButton {
                size: 24
                glyph: "minimize"
                visible: root.staged
                objectName: root.objectName + ".minimize"
                Accessible.name: qsTr("Minimize")
                onClicked: Models.SessionActions.minimize(root.sessionId)
            }
            KIconButton {
                size: 24
                glyph: "close"
                destructive: true
                enabled: root.session.canClose === true
                objectName: root.objectName + ".close"
                Accessible.name: qsTr("Close session")
                onClicked: root.closeRequested()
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
