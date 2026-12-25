import QtQuick
import QtQuick.Layouts
import QtQuick.Templates as T
import Kodosi 1.0
import Kodosi.Models 1.0 as Models

/// A session of the project in the row of tabs. The open one has the colors of its terminal.
KKey {
    id: root

    required property string sessionId
    required property bool selected
    readonly property var session: Models.Sessions.of(sessionId).fields
    readonly property var viewers: Identity.viewers(session)
    readonly property Look look: KodosiTheme.lookNamed(session.look)
    readonly property Look shownLook: selected ? look : KodosiTheme.look

    signal menuAsked(position: point)

    implicitHeight: 28
    implicitWidth: row.implicitWidth + 20
    radius: height / 2
    focusInk: look.accentStrong
    tip: session.folderName ? qsTr("%1 on %2").arg(session.folderName, session.hostLabel || "") : session.hostLabel || ""
    Accessible.name: session.name || qsTr("Session")
    Accessible.role: Accessible.PageTab
    Accessible.selected: selected

    contentItem: Item {
        RowLayout {
            id: row

            x: 6
            anchors.verticalCenter: parent.verticalCenter
            spacing: 7

            AgentMark { program: root.session.program || ""; size: 18; asleep: !root.selected; session: root.session }
            Footnote {
                text: root.session.name || qsTr("Session")
                color: root.selected ? root.look.ink : root.hovered ? KodosiTheme.ink : KodosiTheme.inkMuted
                font.weight: Font.Medium
            }
            AvatarStack {
                visible: root.viewers.length > 0
                userIds: root.viewers
                size: 16
                limit: 2
                look: root.shownLook
                ring: root.selected ? root.look.bandSelected : KodosiTheme.well
            }
            HelperMarks { session: root.session }
            StatusSign { session: root.session; look: root.shownLook; size: 12 }
        }
    }
    background: Rectangle {
        radius: height / 2
        color: root.look.bandSelected
        visible: root.selected
    }
    onClicked: Models.SessionOpener.activateInProject(sessionId)
    T.ContextMenu.onRequested: position => {
        if (session.isOwner === true)
            menuAsked(position)
    }
}
