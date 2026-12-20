pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick

/// A session's own two keys at the end of its header: its menu and Close. The header of the session and
/// the header of its open canvas both end with them.
Row {
    id: root

    required property var session
    required property string sessionId
    required property Look look
    /// The name the keys' identifiers start with, as the session's tile has it.
    required property string identifier
    property bool chatting: false
    property bool projectEmbedded: false
    property bool zoomed: false
    /// The session's canvas is open on a stage that holds both, so the menu offers the canvas more room.
    property bool canvasWidens: false
    /// The canvas covers the session.
    property bool canvasWide: false
    /// The tile is not the one you are working in, so its keys stand back.
    property bool resting: false

    signal widenRequested(bool wide)
    signal shareRequested()
    signal inspectRequested()
    signal findRequested()
    signal closeRequested()

    spacing: 0
    opacity: resting ? 0.6 : 1

    Behavior on opacity { NumberAnimation { duration: KodosiTheme.motionFade } }

    KIconButton {
        id: actionsKey

        glyph: "more"
        size: 26
        terminalLook: root.look
        open: actionsMenu.visible
        objectName: root.identifier + ".actions"
        Accessible.id: objectName
        Accessible.name: qsTr("Actions")
        onClicked: actionsMenu.popup(actionsKey, actionsKey.width - actionsMenu.width, actionsKey.height + 4)

        SessionActionsMenu {
            id: actionsMenu

            chatting: root.chatting
            session: root.session
            sessionId: root.sessionId
            identifier: root.identifier
            projectEmbedded: root.projectEmbedded
            zoomed: root.zoomed
            canvasWidens: root.canvasWidens
            canvasWide: root.canvasWide
            onWidenRequested: wide => root.widenRequested(wide)
            onShareRequested: root.shareRequested()
            onInspectRequested: root.inspectRequested()
            onFindRequested: root.findRequested()
        }
    }
    KIconButton {
        glyph: "close"
        size: 26
        terminalLook: root.look
        destructive: true
        objectName: root.identifier + ".close"
        Accessible.id: objectName
        Accessible.name: qsTr("Close session")
        onClicked: root.closeRequested()
    }
}
