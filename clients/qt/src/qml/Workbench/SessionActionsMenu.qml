import Kodosi 1.0
import QtQuick
import Kodosi.Models 1.0 as Models

/// What someone can do with an open session.
KMenu {
    id: root

    required property var session
    required property string sessionId
    property bool chatting: false
    property bool projectEmbedded: false
    property bool zoomed: false
    /// The session's canvas is open on a stage that holds both, so it can take the session's room too.
    property bool canvasWidens: false
    /// The canvas covers the session.
    property bool canvasWide: false

    signal widenRequested(bool wide)

    KMenuItem {
        id: find

        visible: root.chatting && root.session.startingChat !== true && root.session.status !== "closing"
        iconName: "search"
        text: Models.Shortcuts.titles.findInChat
        hint: Models.Shortcuts.hints.findInChat
        onTriggered: Ask.find(root.sessionId)
    }
    KMenuSeparator { visible: find.visible }
    KMenuItem {
        text: qsTr("Minimize")
        iconName: "minimize"
        onTriggered: Models.DesktopState.minimize(root.sessionId)
    }
    KMenuItem {
        text: root.zoomed ? qsTr("Show all") : qsTr("Zoom")
        iconName: root.zoomed ? "shrink" : "expand"
        visible: !root.projectEmbedded
        onTriggered: {
            Models.DesktopState.selectSession(root.sessionId);
            Models.DesktopState.toggleFocusForSelectedSession();
        }
    }
    KMenuItem {
        text: root.canvasWide ? qsTr("Side by side") : qsTr("More room for the canvas")
        iconName: "canvas"
        visible: root.canvasWidens
        onTriggered: root.widenRequested(!root.canvasWide)
    }
    KMenuItem {
        text: qsTr("Share…")
        iconName: "share"
        visible: root.session.isOwner === true
        onTriggered: Ask.share(root.sessionId)
    }
    KMenuItem {
        text: qsTr("Details")
        iconName: "info"
        onTriggered: Ask.details(root.sessionId)
    }
    KMenuItem {
        text: qsTr("Remove from project")
        iconName: "leave"
        destructive: true
        visible: !!root.session.projectId && root.session.isOwner === true
        onTriggered: Models.SessionActions.attachProject(root.sessionId, "")
    }
}
