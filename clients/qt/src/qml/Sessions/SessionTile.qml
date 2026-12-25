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
    readonly property bool active: Models.Stage.selected === sessionId
    readonly property bool ringed: active && !projectEmbedded
    property bool componentReady: false
    readonly property bool shown: componentReady && visible && Window.visibility !== Window.Minimized
        && Window.visibility !== Window.Hidden
    readonly property bool takesKeys: terminal.activeFocus && terminal.terminalReady && terminal.canType
    property string shownId: ""
    property bool zoomed: false
    required property string sessionId
    readonly property var session: Models.Sessions.of(sessionId).fields
    readonly property Look look: KodosiTheme.lookNamed(session.look)
    readonly property string sessionName: session.name || qsTr("Session")
    readonly property bool closing: session.status === "closing"
    readonly property bool away: session.away === true && !session.noAccess
    readonly property var power: away ? Models.Devices.power[session.hostDeviceId || ""] || ({}) : ({})
    readonly property bool unreachable: session.unreachable === true
    readonly property bool remoteConnected: session.kind === "remote" && session.connected === true
    readonly property bool waitsForConnection: session.waitsForConnection === true
    readonly property string shownFace: session.shownFace || "terminal"
    final readonly property bool chatting: session.showsChat === true
    readonly property bool chatPending: chatting && session.showsChatProgress === true
    readonly property bool chatWritable: (chatView.item as SessionChatView)?.chat?.canCompose === true
    /// Why no terminal is shown. The first reason that holds counts.
    readonly property string absence: session.noAccess ? "noAccess" : closing ? "closing" : lost ? "lost"
        : unreachable && !remoteConnected ? "unreachable" : away ? "away" : session.troubled ? "cutOff" : ""
    /// The terminal went or did not come. Why, as far as that is known.
    property bool lost: false
    property string loss: ""
    /// The terminal is on its way, and nothing else says why it is not there yet.
    readonly property bool connects: !terminal.terminalReady && absence.length === 0

    function bindTerminal(): void {
        lost = false;
        header.problem = "";
        Models.TerminalSurfaces.bind(terminal, sessionId);
    }
    function forceTerminalFocus(): void {
        giveKeys(true);
    }
    /// The keyboard comes back here, but nobody picked the session.
    function returnKeys(): void {
        giveKeys(false);
    }
    function giveKeys(picked: bool): void {
        if (!visible || !enabled || !interactionEnabled || header.renaming || (!active && !projectEmbedded))
            return;
        if (!chatting) {
            if (picked)
                terminal.pick();
            else
                terminal.forceActiveFocus(Qt.PopupFocusReason);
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
        Models.SessionOpener.giveTypedKeys(id, terminal, () =>
            root.Window.active && root.sessionId === id && root.takesKeys && terminal.visible && terminal.enabled);
    }
    /// For a session that comes by itself. Someone who writes elsewhere keeps the keyboard.
    function offerKeys(): void {
        const holder = Window.activeFocusItem;
        if (!(holder instanceof TextEdit) && !(holder instanceof TextInput))
            forceTerminalFocus();
    }
    /// The session came to the front. When a click on a key or into a field of its chat did that, the keyboard stays there,
    /// or the click is lost. A text that is only read needs no keyboard.
    function takeOfferedKeys(): void {
        const text = Window.activeFocusItem as TextEdit;
        if ((chatView.item as SessionChatView)?.activeFocus !== true || text?.readOnly)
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
        Models.Stage.select(sessionId);
    }
    function retry(): void {
        if (projectEmbedded ? Models.SessionOpener.activateInProject(sessionId) : Models.SessionOpener.activate(sessionId))
            bindTerminal();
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
            bindTerminal();
        }
        reportShown();
    }
    onSessionChanged: reportShown()
    onShownChanged: reportShown()
    onTakesKeysChanged: {
        if (terminal.activeFocus && !takesKeys)
            Models.SessionOpener.loseTypedKeys(sessionId);
        giveTypedKeys();
    }

    Connections {
        function onAttachmentReady(view: Models.TerminalView, id: string) {
            if (view === terminal && id === root.sessionId)
                root.lost = false;
        }
        function onAttachmentLost(view: Models.TerminalView, id: string, reason: string) {
            if (view !== terminal || id !== root.sessionId)
                return;
            root.loss = reason;
            root.lost = true;
        }

        target: Models.TerminalSurfaces
    }
    Connections {
        function onFind(sessionId: string) {
            // A canvas that covers the session steps back first.
            if (sessionId === root.sessionId && root.shown)
                Qt.callLater(root.findInChat);
        }

        target: Ask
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
        }
        Loader {
            Layout.fillWidth: true
            active: root.session.usesWindow === true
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
                settings: Models.DesktopSettings.terminal
                dark: root.look.dark

                onFocused: root.select()
                onContextMenuRequested: (x, y) => {
                    const point = terminal.mapToItem(root, x, y);
                    (context.made() as KMenu).popup(point.x, point.y);
                }
                onClipboardReadRequested: {
                    const question = clipboardRead.made() as ClipboardReadDialog;
                    if (question.visible)
                        terminal.answerClipboardRead(false);
                    else
                        question.open();
                }
                onTerminalReadyChanged: if (!terminal.terminalReady) (clipboardRead.item as ClipboardReadDialog)?.close()
                onLinkActivated: link => Models.Links.follow(link, Identity.otherComputer(root.session))
                onOperationError: message => header.problem = message
                onPicturePasted: path => Models.SessionActions.pastePicture(root.sessionId, path)
                onFilesPasted: paths => Models.SessionActions.pasteFiles(root.sessionId, paths)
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
                }
            }
            Loader {
                anchors.centerIn: parent
                active: root.chatPending
                sourceComponent: ShimmerText {
                    active: true
                    text: root.closing ? qsTr("Closing") : qsTr("Connecting")
                    color: root.look.inkMuted
                    font.pixelSize: KodosiTheme.fontFootnote
                    Accessible.ignored: false
                    Accessible.name: text
                }
            }
            ReconnectingNotice {
                anchors.horizontalCenter: parent.horizontalCenter
                anchors.top: parent.top
                anchors.topMargin: 10
                look: root.look
                shown: root.waitsForConnection && (root.chatting || terminal.terminalReady)
            }
            Loader {
                anchors.right: parent.right
                anchors.bottom: parent.bottom
                anchors.margins: 10
                active: root.session.kind === "remote"
                sourceComponent: SendingCard {
                    width: Math.min(implicitWidth, root.width - 30)
                    sessionId: root.sessionId
                    session: root.session
                    look: root.look
                }
            }
            Connections {
                target: Models.Sessions
                function onSendFailed(sessionId: string, message: string) {
                    if (sessionId === root.sessionId)
                        header.problem = message;
                }
            }
            Timer {
                id: grace
                interval: 300
                running: root.connects
            }
            Loader {
                anchors.fill: parent
                active: !root.chatting && (!terminal.terminalReady || root.lost)
                sourceComponent: Rectangle {
                    id: cover

                    color: root.look.terminal

                    ColumnLayout {
                        anchors.centerIn: parent
                        spacing: 14
                        width: Math.min(320, cover.width - 32)

                        CursorBlock {
                            Layout.alignment: Qt.AlignHCenter
                            Layout.preferredWidth: 12
                            Layout.preferredHeight: 22
                            visible: root.connects && !grace.running
                            blinks: visible
                            color: root.look.accent
                        }
                        ShimmerText {
                            Layout.alignment: Qt.AlignHCenter
                            visible: root.connects && !grace.running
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
                            loss: root.loss
                            look: root.look
                            onRetryRequested: root.retry()
                        }
                    }
                }
            }
        }
        Loader {
            Layout.fillWidth: true
            Layout.leftMargin: 5
            Layout.rightMargin: 5
            Layout.bottomMargin: 5
            active: root.session.programOutside === true || !!root.session.programNote
            visible: (item as TileNote)?.shown === true
            sourceComponent: TileNote {
                sessionId: root.sessionId
                session: root.session
                look: root.look
            }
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
            if (Models.Stage.staged.indexOf(id) < 0)
                Models.SessionOpener.activate(id)
            Models.Stage.move(id, root.sessionId)
        }
    }
    Loader {
        anchors.top: parent.top
        anchors.right: parent.right
        anchors.topMargin: 46
        anchors.rightMargin: 12
        active: !!root.session.joined
        sourceComponent: JoinCard {
            joined: root.session.joined
            look: root.look
        }
    }

    Later {
        id: context
        sourceComponent: KMenu {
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
    }
    Later {
        id: clipboardRead
        sourceComponent: ClipboardReadDialog {
            sessionName: root.sessionName

            onAnswered: allowed => terminal.answerClipboardRead(allowed)
        }
    }
}
