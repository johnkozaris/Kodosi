pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import QtQuick.Layouts
import Kodosi.Models 1.0 as Models

Item {
    id: root

    property bool projectEmbedded: false
    property bool joined: false
    property bool canvasOpen: false
    property bool accessibilitySuppressed: false
    property bool interactionEnabled: true
    readonly property bool active: Models.DesktopState.selectedSessionId === sessionId
    readonly property bool ringed: active && !projectEmbedded
    property bool componentReady: false
    readonly property bool shown: componentReady && visible && Window.visibility !== Window.Minimized
        && Window.visibility !== Window.Hidden
    readonly property bool takesKeys: terminal.activeFocus && terminal.terminalReady && terminal.canType
    property string shownId: ""
    property bool zoomed: false
    required property string sessionId
    property var session: ({})
    readonly property Look look: KodosiTheme.lookNamed(session.look)
    readonly property string sessionName: session.name || qsTr("Session")
    readonly property bool closing: session.status === "closing"
    readonly property bool away: session.away === true && !session.noAccess
    readonly property var power: away ? Models.Devices.power[session.hostDeviceId || ""] || ({}) : ({})
    readonly property bool unreachable: Identity.unreachable(session)
    readonly property bool remoteConnected: session.kind === "remote" && session.connectionState === "connected"
    readonly property bool waitsForConnection: remoteConnected && (session.status === "reconnecting" || session.stalled === true)
    readonly property string shownFace: session.shownFace || "terminal"
    final readonly property bool chatting: shownFace === "chat" && (session.kind === "local" || session.connectionState === "connected")
    readonly property bool chatPending: chatting && (session.startingChat === true || closing)
    readonly property bool chatWritable: (chatView.item as SessionChatView)?.chat?.canWrite === true
    /// Why no terminal is shown. The first reason that holds counts.
    readonly property string absence: session.noAccess ? "noAccess" : closing ? "closing" : terminalError.length > 0 ? "failed"
        : unreachable && !remoteConnected ? "unreachable" : away ? "away" : ""
    property string terminalError: ""
    property bool connectingLong: false

    signal inspectSessionRequested(string sessionId)
    signal shareSessionRequested(string sessionId)
    signal canvasRequested(string section)

    function bindTerminal(): void {
        terminalError = "";
        header.problem = "";
        if (!Models.TerminalSurfaces.bind(terminal, sessionId))
            terminalError = qsTr("This session is not available now.");
    }
    function forceTerminalFocus(): void {
        if (!visible || !enabled || !interactionEnabled || header.renaming || (!active && !projectEmbedded))
            return;
        if (!chatting) {
            terminal.forceActiveFocus(Qt.ShortcutFocusReason);
            giveTypedKeys();
        } else if (chatWritable) {
            (chatView.item as SessionChatView)?.focusComposer();
        } else {
            root.forceActiveFocus(Qt.ShortcutFocusReason);
        }
    }
    /// What the person typed before the terminal had the keyboard.
    function giveTypedKeys(): void {
        if (!takesKeys)
            return;
        const id = sessionId;
        Models.SessionActions.giveTypedKeys(id, terminal, () =>
            root.Window.active && root.sessionId === id && root.takesKeys && terminal.visible && terminal.enabled);
    }
    /// For a session that comes by itself. Someone who writes elsewhere keeps the keyboard.
    function offerKeys(): void {
        const holder = Window.activeFocusItem;
        if (!(holder instanceof TextEdit) && !(holder instanceof TextInput))
            forceTerminalFocus();
    }
    function focusIfFree(): void {
        if (keysAreFree())
            forceTerminalFocus();
    }
    function pickFace(face: string): void {
        select();
        if (face === shownFace)
            forceTerminalFocus();
        else
            Models.SessionActions.pickFace(sessionId, face);
    }
    function keysAreFree(): bool {
        const focused = Window.activeFocusItem;
        for (let item = focused; item; item = item.parent) {
            if (item === root)
                return true;
        }
        for (let item = root; item; item = item.parent) {
            if (item === focused)
                return true;
        }
        return !focused;
    }
    function refreshSession(): void {
        session = Models.Sessions.presentationForSession(sessionId);
        reportShown();
    }
    function reportShown(): void {
        const id = shown && session.id === sessionId ? sessionId : "";
        if (id === shownId)
            return;
        if (shownId !== "")
            Models.Sessions.setVisible(shownId, false);
        shownId = id;
        if (id !== "")
            Models.Sessions.setVisible(id, true);
    }
    function select(): void {
        Models.DesktopState.selectSession(sessionId);
    }
    function requestClose(): void {
        closeConfirmation.ask(root.sessionId, root.sessionName);
    }
    function findInChat(): void {
        (chatView.item as SessionChatView)?.find();
    }

    onShownFaceChanged: Qt.callLater(focusIfFree)
    onChatWritableChanged: if (chatWritable && activeFocus) Qt.callLater(focusIfFree)

    Accessible.ignored: accessibilitySuppressed || !visible
    Accessible.name: qsTr("%1 session").arg(sessionName)
    Accessible.role: Accessible.Pane

    Component.onCompleted: {
        refreshSession();
        componentReady = true;
        bindTerminal();
    }
    Component.onDestruction: {
        if (shownId !== "")
            Models.Sessions.setVisible(shownId, false);
        Models.TerminalSurfaces.detach(terminal);
    }
    onSessionIdChanged: {
        if (componentReady) {
            Models.TerminalSurfaces.detach(terminal);
            refreshSession();
            bindTerminal();
        }
        reportShown();
    }
    onShownChanged: reportShown()
    onTakesKeysChanged: giveTypedKeys()

    Connections {
        function onChanged() {
            root.refreshSession();
        }

        target: Models.Sessions
    }
    Connections {
        function onAttachmentReady(surface: Models.TerminalView, id: string) {
            if (surface === terminal && id === root.sessionId)
                root.terminalError = "";
        }
        function onAttachmentRejected(surface: Models.TerminalView, id: string, reason: string) {
            if (surface === terminal && id === root.sessionId)
                root.terminalError = reason;
        }

        target: Models.TerminalSurfaces
    }
    Connections {
        function onFindRequested(sessionId: string) {
            if (sessionId === root.sessionId && root.shown)
                root.findInChat();
        }

        target: Models.DesktopState
    }
    HoverHandler { id: tileHover }
    Raised {
        anchors.fill: parent
        visible: !root.joined
        radius: KodosiTheme.radiusTile
        fill: root.chatting ? root.look.sheet : root.look.terminal
        rim: false
    }
    ColumnLayout {
        anchors.fill: parent
        spacing: 0

        SessionTileHeader {
            id: header

            Layout.fillWidth: true
            Layout.preferredHeight: 38
            session: root.session
            sessionId: root.sessionId
            sessionName: root.sessionName
            look: root.look
            power: root.power
            away: root.away
            unreachable: root.unreachable
            active: root.active
            joined: root.joined
            projectEmbedded: root.projectEmbedded
            canvasOpen: root.canvasOpen
            chatting: root.chatting
            zoomed: root.zoomed
            pointed: tileHover.hovered
            onSelected: root.select()
            onFacePicked: face => root.pickFace(face)
            onKeysReturned: root.forceTerminalFocus()
            onCanvasRequested: section => root.canvasRequested(section)
            onShareRequested: root.shareSessionRequested(root.sessionId)
            onInspectRequested: root.inspectSessionRequested(root.sessionId)
            onFindRequested: root.findInChat()
            onCloseRequested: root.requestClose()
        }
        Loader {
            Layout.fillWidth: true
            active: root.session.hasDesktopRun === true
            visible: active
            sourceComponent: WindowControl {
                sessionId: root.sessionId
                session: root.session
            }
        }
        Item {
            Layout.fillHeight: true
            Layout.fillWidth: true
            Layout.topMargin: 3
            Layout.leftMargin: 5
            Layout.rightMargin: 5
            Layout.bottomMargin: 5

            Models.TerminalView {
                id: terminal
                enabled: root.interactionEnabled
                visible: !root.chatting

                anchors.fill: parent
                asksBeforeClipboardRead: root.session.isOwner !== true
                otherComputer: root.session.kind === "local" ? "" : (root.session.hostLabel || "")
                settings: Models.DesktopSettings.terminal
                dark: root.look.dark

                onFocused: root.select()
                onContextMenuRequested: (x, y) => {
                    const point = terminal.mapToItem(root, x, y);
                    context.popup(point.x, point.y);
                }
                onClipboardReadRequested: {
                    if (clipboardRead.visible)
                        terminal.answerClipboardRead(false)
                    else
                        clipboardRead.open()
                }
                onTerminalReadyChanged: if (!terminal.terminalReady) clipboardRead.close()
                onLinkQuestionRequested: (link, target) => linkReview.ask(link, target)
                onLinkRefused: (target, reason) => linkReview.refuse(target, reason)
                onOperationError: message => header.problem = message || qsTr("Session action failed")
                onPicturePasted: path => Models.SessionActions.pastePicture(root.sessionId, path)
                onFilesPasted: paths => Models.SessionActions.pasteFiles(root.sessionId, paths)
                onTerminalClosed: reason => root.terminalError = reason || qsTr("The session closed.")
                onTerminalError: message => root.terminalError = message || qsTr("This session is not available now.")
            }
            Loader {
                id: chatView

                anchors.fill: parent
                active: root.chatting && !root.chatPending
                enabled: root.interactionEnabled
                visible: active
                sourceComponent: SessionChatView {
                    sessionId: root.sessionId
                    shown: root.shown
                    session: root.session
                    look: root.look

                    onFocused: root.select()
                    onTerminalRequested: root.pickFace("terminal")
                    onCanvasItemRequested: key => {
                        Models.Canvas.reveal(root.sessionId, key)
                        root.canvasRequested("")
                    }
                    onLinkActivated: link => linkReview.follow(link, terminal.otherComputer)
                }
            }
            ShimmerText {
                anchors.centerIn: parent
                visible: root.chatPending
                active: visible
                text: root.closing ? qsTr("Closing") : qsTr("Connecting")
                color: root.look.inkMuted
                font.pixelSize: KodosiTheme.fontFootnote
                Accessible.ignored: !visible
                Accessible.name: text
            }
            ReconnectingNotice {
                anchors.horizontalCenter: parent.horizontalCenter
                anchors.top: parent.top
                anchors.topMargin: 10
                look: root.look
                shown: root.waitsForConnection && terminal.terminalReady
            }
            SendingCard {
                anchors.right: parent.right
                anchors.bottom: parent.bottom
                anchors.margins: 10
                width: Math.min(implicitWidth, parent.width - 20)
                sessionId: root.sessionId
                session: root.session
                look: root.look
            }
            Connections {
                target: Models.Sessions
                function onSendFailed(sessionId: string, message: string) {
                    if (sessionId === root.sessionId)
                        header.problem = message;
                }
            }
            Timer {
                interval: 300
                running: !terminal.terminalReady && root.absence.length === 0

                onRunningChanged: root.connectingLong = false
                onTriggered: root.connectingLong = true
            }
            Rectangle {
                anchors.fill: parent
                color: root.look.terminal
                visible: !root.chatting && (!terminal.terminalReady || root.terminalError.length > 0)

                ColumnLayout {
                    anchors.centerIn: parent
                    spacing: 14
                    width: Math.min(320, parent.width - 32)

                    CursorBlock {
                        Layout.alignment: Qt.AlignHCenter
                        Layout.preferredWidth: 12
                        Layout.preferredHeight: 22
                        visible: root.connectingLong
                        blinks: visible
                        color: root.look.accent
                    }
                    ShimmerText {
                        Layout.alignment: Qt.AlignHCenter
                        visible: root.connectingLong
                        text: qsTr("Connecting")
                        active: visible
                        color: root.look.ink
                        font.pixelSize: KodosiTheme.fontHeadline
                        font.weight: Font.DemiBold
                        Accessible.ignored: false
                        Accessible.name: qsTr("Connecting to the session")
                    }
                    TileNotice {
                        Layout.fillWidth: true
                        visible: root.absence.length > 0
                        absence: root.absence
                        session: root.session
                        power: root.power
                        error: root.terminalError
                        look: root.look
                        onRetryRequested: {
                            root.terminalError = "";
                            const activated = root.projectEmbedded ? Models.SessionActions.activateInProject(root.sessionId) : Models.SessionActions.activate(root.sessionId);
                            if (activated && !Models.TerminalSurfaces.retry(terminal, root.sessionId))
                                root.terminalError = qsTr("The session could not connect again.");
                        }
                    }
                }
            }
        }
        TileNote {
            Layout.fillWidth: true
            Layout.leftMargin: 5
            Layout.rightMargin: 5
            Layout.bottomMargin: 5
            sessionId: root.sessionId
            session: root.session
            look: root.look
        }
    }
    Rectangle {
        anchors.fill: parent
        visible: !root.joined
        radius: KodosiTheme.radiusTile
        color: "transparent"
        border.width: 1
        border.color: root.ringed ? KodosiTheme.mix(root.look.accent, root.look.hairline, 0.55) : KodosiTheme.alpha(root.look.hairline, 0.8)

        Behavior on border.color { ColorAnimation { duration: KodosiTheme.motionFade } }
    }
    DosiTouch {
        anchors.fill: parent
        sessionId: root.sessionId
        look: root.look
    }
    SessionDropArea {
        id: placing

        anchors.fill: parent
        enabled: !root.projectEmbedded
        radius: KodosiTheme.radiusTile
        dashed: false
        containmentMask: QtObject {
            function contains(spot: point): bool {
                return spot.x >= 0 && spot.y >= 0 && spot.x < placing.width
                    && spot.y < (root.chatting ? header.height : placing.height)
            }
        }

        onSessionDropped: id => {
            if (id === root.sessionId)
                return
            if (Models.DesktopState.stagedSessionIds.indexOf(id) < 0)
                Models.SessionActions.activate(id)
            Models.DesktopState.moveStaged(id, root.sessionId)
        }
    }
    JoinCard {
        anchors.top: parent.top
        anchors.right: parent.right
        anchors.topMargin: 46
        anchors.rightMargin: 12
        joined: root.session.joined
        look: root.look
    }

    KMenu {
        id: context

        KMenuItem {
            enabled: terminal.hasSelection
            iconName: "copy"
            text: qsTr("Copy")

            onTriggered: terminal.copySelectionToClipboard()
        }
        KMenuItem {
            enabled: terminal.terminalReady
            iconName: "paste"
            text: qsTr("Paste")

            onTriggered: terminal.pasteFromClipboard()
        }
    }
    ClipboardReadDialog {
        id: clipboardRead
        sessionName: root.sessionName

        onAnswered: allowed => terminal.answerClipboardRead(allowed)
    }
    LinkDialog {
        id: linkReview

        onCopyRequested: target => terminal.copyText(target)
    }
    CloseSessionDialog {
        id: closeConfirmation
    }
}
