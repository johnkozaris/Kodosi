import Kodosi 1.0
import QtQuick
import Kodosi.Models 1.0 as Models

/// What someone can do with a session in the sidebar.
KMenu {
    id: root

    property string sessionId: ""
    readonly property var session: Models.Sessions.of(sessionId).fields

    signal renameChosen(string sessionId)

    KMenuItem { text: qsTr("Open"); iconName: "terminal"; onTriggered: Models.SessionActions.activate(root.sessionId) }
    KMenuItem {
        text: Models.DesktopState.pinnedSessionIds.indexOf(root.sessionId) >= 0 ? qsTr("Unpin") : qsTr("Pin")
        iconName: "pin"
        onTriggered: Models.DesktopState.togglePin(root.sessionId)
    }
    MarkUnreadItem {
        unread: Models.Sessions.unseen.indexOf(root.sessionId) >= 0
        onMarked: unread => Models.SessionActions.markUnread(root.sessionId, unread)
    }
    KMenuItem { text: qsTr("Rename"); iconName: "edit"; enabled: root.session.isOwner === true; onTriggered: root.renameChosen(root.sessionId) }
    KMenuItem { text: qsTr("Share…"); iconName: "share"; enabled: root.session.isOwner === true; onTriggered: Ask.share(root.sessionId) }
    KMenuItem { text: qsTr("Details"); iconName: "info"; onTriggered: Ask.details(root.sessionId) }
    KMenuSeparator {}
    KMenuItem { text: qsTr("Minimize"); iconName: "minimize"; enabled: Models.DesktopState.stagedSessionIds.indexOf(root.sessionId) >= 0; onTriggered: Models.DesktopState.minimize(root.sessionId) }
    KMenuItem { text: qsTr("Close…"); iconName: "close"; destructive: true; enabled: root.session.canClose === true; onTriggered: Ask.close([root.sessionId]) }
}
