pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import QtQuick.Controls.Basic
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
    property bool renaming: false
    readonly property bool shown: componentReady && visible && Window.visibility !== Window.Minimized
        && Window.visibility !== Window.Hidden
    readonly property bool takesKeys: terminal.activeFocus && terminal.terminalReady
    property string shownId: ""
    property bool zoomed: false
    required property string sessionId
    property var session: ({})
    readonly property Look look: KodosiTheme.lookNamed(session.look)
    readonly property string sessionName: session.name || qsTr("Session")
    readonly property var viewers: Identity.viewers(session)
    readonly property bool closing: session.status === "closing"
    readonly property bool away: session.away === true && !session.noAccess
    readonly property var power: away ? Models.Devices.power[session.hostDeviceId || ""] || ({}) : ({})
    readonly property bool unreachable: Identity.unreachable(session)
    readonly property bool remoteConnected: session.kind === "remote" && session.connectionState === "connected"
    readonly property string remoteState: !remoteConnected ? "" : unreachable ? qsTr("Offline") : session.trouble || ""
    readonly property bool lostComputer: remoteConnected && away && !unreachable
    readonly property bool waitsForConnection: remoteConnected && (session.status === "reconnecting" || session.stalled === true)
    readonly property string notice: remoteConnected && !away && session.status !== "reconnecting" ? session.message || "" : ""
    readonly property string shownFace: session.shownFace || "terminal"
    final readonly property bool chatting: shownFace === "chat" && (session.kind === "local" || session.connectionState === "connected")
    readonly property bool chatPending: chatting && (session.startingChat === true || closing)
    readonly property bool chatWritable: (chatView.item as SessionChatView)?.chat?.canWrite === true
    /// Why no terminal is shown. The first reason that holds counts.
    readonly property string absence: session.noAccess ? "noAccess" : closing ? "closing" : terminalError.length > 0 ? "failed"
        : unreachable && !remoteConnected ? "unreachable" : away ? "away" : ""
    property string terminalError: ""
    property bool connectingLong: false
    property string terminalOperationError: ""

    signal inspectSessionRequested(string sessionId)
    signal shareSessionRequested(string sessionId)
    signal canvasRequested(string section)

    function bindTerminal(): void {
        terminalError = "";
        terminalOperationError = "";
        if (!Models.TerminalSurfaces.bind(terminal, sessionId))
            terminalError = qsTr("This session is not available now.");
    }
    function forceTerminalFocus(): void {
        if (!visible || !enabled || !interactionEnabled || renaming || (!active && !projectEmbedded))
            return;
        if (!chatting)
            terminal.forceActiveFocus(Qt.ShortcutFocusReason);
        else if (chatWritable)
            (chatView.item as SessionChatView)?.focusComposer();
        else
            root.forceActiveFocus(Qt.ShortcutFocusReason);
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
        const before = viewers;
        session = Models.Sessions.presentationForSession(sessionId);
        reportShown();
        const added = viewers.find(user => before.indexOf(user) < 0);
        if (added && componentReady)
            joinCard.welcome(added);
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
    function endRename(): void {
        renaming = false;
        forceTerminalFocus();
    }

    onShownFaceChanged: Qt.callLater(focusIfFree)
    onChatWritableChanged: if (chatWritable && activeFocus) Qt.callLater(focusIfFree)

    Accessible.id: objectName
    Accessible.ignored: accessibilitySuppressed || !visible
    Accessible.name: qsTr("%1 session").arg(sessionName)
    Accessible.role: Accessible.Pane
    objectName: "stage.tile." + sessionId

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
    onTakesKeysChanged: {
        if (!takesKeys)
            return;
        const id = sessionId;
        Models.SessionActions.giveTypedKeys(id, terminal, () =>
            root.Window.active && root.sessionId === id && root.takesKeys && terminal.visible && terminal.enabled);
    }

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

        Rectangle {
            id: header

            Layout.fillWidth: true
            Layout.preferredHeight: 38
            topLeftRadius: KodosiTheme.radiusTile
            topRightRadius: KodosiTheme.radiusTile
            color: root.joined ? "transparent" : root.active ? root.look.bandSelected : root.look.band

            TapHandler { onTapped: root.select() }
            SessionDragSource {
                anchors.fill: parent
                enabled: !root.projectEmbedded
                sessionId: root.sessionId
            }
            RowLayout {
                id: headerRow

                anchors.fill: parent
                anchors.leftMargin: root.projectEmbedded ? 11 : 9
                anchors.rightMargin: root.canvasOpen ? 20 : 6
                spacing: 8

                AgentMark {
                    visible: !root.projectEmbedded
                    program: root.session.program || ""
                    size: 20
                    session: root.session
                }
                KKey {
                    id: nameButton

                    Layout.maximumWidth: Math.max(80, root.width * 0.4)
                    Layout.leftMargin: -6
                    Layout.rightMargin: -6
                    implicitHeight: KodosiTheme.scaled(24)
                    focusInk: root.look.accentStrong
                    visible: !root.projectEmbedded && !root.renaming
                    enabled: root.session.isOwner === true
                    tip: enabled ? qsTr("Rename") : ""
                    leftPadding: 6
                    rightPadding: 6
                    objectName: root.objectName + ".name"
                    Accessible.name: root.sessionName
                    Accessible.description: enabled ? qsTr("Renames the session") : ""
                    onClicked: {
                        root.select();
                        root.renaming = true;
                    }

                    background: Rectangle {
                        radius: KodosiTheme.radiusXs
                        color: nameButton.hovered && nameButton.enabled
                            ? KodosiTheme.mix(root.look.lifted, root.look.ink, 0.1) : "transparent"
                        Behavior on color { ColorAnimation { duration: KodosiTheme.motionHover } }
                    }
                    contentItem: PlainLabel {
                        text: root.sessionName
                        color: root.look.ink
                        font.weight: Font.DemiBold
                        elide: Text.ElideRight
                        verticalAlignment: Text.AlignVCenter
                    }
                }
                KTextField {
                    Layout.preferredWidth: Math.min(240, Math.max(140, root.width * 0.35))
                    implicitHeight: KodosiTheme.scaled(24)
                    visible: root.renaming
                    compact: true
                    leftPadding: 8
                    color: root.look.ink
                    selectionColor: root.look.accent
                    selectedTextColor: root.look.accentInk
                    objectName: root.objectName + ".nameField"
                    Accessible.name: qsTr("Session name")
                    onVisibleChanged: {
                        if (visible) {
                            text = root.session.name || "";
                            forceActiveFocus();
                            selectAll();
                        }
                    }
                    onAccepted: {
                        Models.SessionActions.rename(root.sessionId, text);
                        root.endRename();
                    }
                    onActiveFocusChanged: {
                        if (!activeFocus && root.renaming)
                            root.renaming = false;
                    }
                    Keys.onEscapePressed: root.endRename()

                    background: Rectangle {
                        radius: KodosiTheme.radiusXs
                        color: root.look.well
                        border.width: 1
                        border.color: KodosiTheme.alpha(root.look.accent, 0.75)
                    }
                }
                Loader {
                    active: !root.projectEmbedded && root.session.canSwitchFace === true
                    visible: active
                    sourceComponent: faceSwitchComponent
                }
                RowLayout {
                    id: location

                    readonly property string host: root.projectEmbedded || root.session.kind === "remote" ? root.session.hostLabel || "" : ""
                    readonly property string place: root.projectEmbedded ? root.session.folderName || "" : root.session.placeName || ""
                    readonly property string placeGlyph: root.projectEmbedded ? "folder"
                        : root.session.placeKind === "container" || root.session.placeKind === "vm" ? "container" : "server"

                    Layout.fillWidth: false
                    Layout.maximumWidth: Math.max(80, root.width * 0.45)
                    visible: host.length > 0 || place.length > 0
                    spacing: 4
                    Accessible.role: Accessible.StaticText
                    Accessible.name: host.length > 0 && place.length > 0 ? qsTr("%1 on %2").arg(place, host) : host + place
                    ToolTip.text: root.projectEmbedded ? root.session.displayDirectory || host : root.session.placeLabel || host
                    ToolTip.visible: locationHover.hovered && ToolTip.text.length > 0
                    ToolTip.delay: Tip.delay

                    HoverHandler { id: locationHover }
                    KIcon {
                        size: KodosiTheme.scaled(11)
                        visible: location.host.length > 0
                        name: Models.Devices.computerIcons[root.session.hostDeviceId || ""] || "machines"
                        color: root.look.inkMuted
                    }
                    PlainLabel {
                        visible: location.host.length > 0
                        text: location.host
                        color: root.look.inkMuted
                        font.pixelSize: KodosiTheme.fontCaption
                        font.weight: Font.Medium
                    }
                    KIcon {
                        size: KodosiTheme.scaled(13)
                        Layout.leftMargin: -2
                        Layout.rightMargin: -2
                        visible: location.host.length > 0 && location.place.length > 0
                        name: "chevron-right"
                        color: root.look.inkFaint
                    }
                    KIcon {
                        size: KodosiTheme.scaled(11)
                        visible: location.place.length > 0
                        name: location.placeGlyph
                        color: KodosiTheme.mix(root.look.ink, root.look.inkMuted, 0.35)
                    }
                    PlainLabel {
                        Layout.fillWidth: true
                        visible: location.place.length > 0
                        text: location.place
                        color: KodosiTheme.mix(root.look.ink, root.look.inkMuted, 0.35)
                        font.pixelSize: KodosiTheme.fontCaption
                        font.weight: Font.Medium
                        elide: Text.ElideMiddle
                    }
                }
                Loader {
                    active: root.projectEmbedded && root.session.canSwitchFace === true
                    visible: active
                    sourceComponent: faceSwitchComponent
                }
                KButton {
                    visible: (root.session.added ?? -1) >= 0
                    compact: true
                    variant: KButton.Ghost
                    text: "+" + root.session.added + " \u2212" + root.session.removed
                    objectName: root.objectName + ".changes"
                    Accessible.name: qsTr("Lines added: %1. Lines removed: %2.").arg(root.session.added).arg(root.session.removed)
                    tip: qsTr("Show the changes")
                    onClicked: {
                        if (Models.SessionActions.showChanges(root.sessionId))
                            root.canvasRequested("files");
                    }
                }
                Item {
                    id: activityAndKeys

                    readonly property real gap: dosiKeys.visible ? headerRow.spacing : 0

                    Layout.fillWidth: true
                    Layout.minimumWidth: dosiKeys.visible ? dosiKeys.narrowest : 0
                    implicitWidth: activityLine.implicitWidth + gap + (dosiKeys.visible ? dosiKeys.widest : 0)
                    implicitHeight: Math.max(activityLine.implicitHeight, dosiKeys.visible ? dosiKeys.implicitHeight : 0)

                    ActivityLine {
                        id: activityLine

                        anchors.verticalCenter: parent.verticalCenter
                        width: Math.max(0, activityAndKeys.width - activityAndKeys.gap - (dosiKeys.visible ? dosiKeys.width : 0))
                        visible: width >= implicitWidth || width >= KodosiTheme.scaled(28)
                        session: root.session
                        color: root.look.inkMuted
                    }
                    DosiKeys {
                        id: dosiKeys

                        anchors.right: parent.right
                        anchors.verticalCenter: parent.verticalCenter
                        sessionId: root.sessionId
                        room: activityAndKeys.width
                    }
                }
                KButton {
                    visible: root.session.offersContinue === true
                    compact: true
                    text: qsTr("Continue")
                    objectName: root.objectName + ".continue"
                    onClicked: Models.SessionActions.continueTask(root.sessionId)
                }
                HelperMarks {
                    session: root.session
                }
                StatusSign {
                    session: root.session
                    look: root.look
                    size: 12
                }
                PlainLabel {
                    Accessible.id: objectName
                    color: root.away || root.unreachable ? root.look.caution : root.look.inkFaint
                    font.pixelSize: KodosiTheme.fontCaption
                    elide: Text.ElideRight
                    objectName: root.objectName + ".state"
                    text: root.lostComputer && root.power.problem ? root.power.problem
                        : root.remoteState || (root.closing ? qsTr("Closing") : "")
                    visible: text.length > 0
                    Layout.maximumWidth: 420
                }
                KButton {
                    compact: true
                    enabled: root.power.canWake === true
                    objectName: root.objectName + ".state.wake"
                    terminalLook: root.look
                    opacity: tileHover.hovered || root.active && !root.joined ? 1 : 0.6
                    text: root.power.busy === "waking" ? qsTr("Waking…") : qsTr("Wake")
                    variant: KButton.Ghost
                    visible: root.lostComputer && root.power.away === "asleep"

                    onClicked: Models.Devices.wake(root.session.hostDeviceId)
                }
                KButton {
                    compact: true
                    objectName: root.objectName + ".state.retry"
                    terminalLook: root.look
                    opacity: tileHover.hovered || root.active && !root.joined ? 1 : 0.6
                    text: qsTr("Try again")
                    variant: KButton.Ghost
                    visible: root.unreachable && root.remoteConnected

                    onClicked: Models.Account.retryConnection()
                }
                PlainLabel {
                    Accessible.id: objectName
                    Layout.fillWidth: true
                    Layout.maximumWidth: Math.ceil(implicitWidth)
                    color: root.look.inkFaint
                    elide: Text.ElideRight
                    font.pixelSize: KodosiTheme.fontCaption
                    objectName: root.objectName + ".notice"
                    text: root.notice
                    visible: root.notice.length > 0
                }
                AvatarStack {
                    visible: root.viewers.length > 0
                    userIds: root.viewers
                    size: 20
                    limit: 3
                    look: root.look
                    ring: root.look.band
                }
                KIconButton {
                    glyph: "warning"
                    size: 26
                    terminalLook: root.look
                    visible: root.terminalOperationError.length > 0
                    glyphColor: root.look.caution
                    Accessible.name: qsTr("Session action failed")
                    onClicked: operationFailure.open()
                }
                Loader {
                    active: !root.canvasOpen
                    visible: active
                    sourceComponent: Row {
                        spacing: 6

                        CanvasSwitch {
                            anchors.verticalCenter: parent.verticalCenter
                            session: root.session
                            look: root.look
                            identifier: root.objectName + ".canvas"
                            onPicked: section => root.canvasRequested(section)
                        }
                        KIconButton {
                            anchors.verticalCenter: parent.verticalCenter
                            glyph: "canvas"
                            size: 26
                            terminalLook: root.look
                            objectName: root.objectName + ".canvasToggle"
                            Accessible.name: qsTr("Canvas")
                            onClicked: root.canvasRequested("")
                        }
                        Rectangle {
                            anchors.verticalCenter: parent.verticalCenter
                            width: 1
                            height: 14
                            color: KodosiTheme.alpha(root.look.hairline, 0.8)
                        }
                        SessionKeys {
                            anchors.verticalCenter: parent.verticalCenter
                            session: root.session
                            sessionId: root.sessionId
                            look: root.look
                            identifier: root.objectName
                            chatting: root.chatting
                            projectEmbedded: root.projectEmbedded
                            zoomed: root.zoomed
                            resting: !tileHover.hovered && !root.active
                            onShareRequested: root.shareSessionRequested(root.sessionId)
                            onInspectRequested: root.inspectSessionRequested(root.sessionId)
                            onFindRequested: (chatView.item as SessionChatView)?.find()
                            onCloseRequested: root.requestClose()
                        }
                    }
                }
            }
            Component {
                id: faceSwitchComponent

                SegmentedPill {
                    compact: true
                    symbolic: true
                    look: root.look
                    identifier: root.objectName + ".face"
                    options: [{ value: "terminal", label: qsTr("Terminal"), icon: "terminal" },
                        { value: "chat", label: qsTr("Chat"), icon: "chat" }]
                    currentValue: root.shownFace
                    onActivated: value => root.pickFace(value)
                }
            }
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

                Accessible.id: objectName
                anchors.fill: parent
                asksBeforeClipboardRead: root.session.isOwner !== true
                otherComputer: root.session.kind === "local" ? "" : (root.session.hostLabel || "")
                cursorBlink: Models.DesktopSettings.cursorBlink
                cursorStyle: Models.DesktopSettings.cursorStyle
                fontFamily: Models.DesktopSettings.fontFamily
                fontPixelSize: Models.DesktopSettings.fontSize
                lineHeight: Models.DesktopSettings.lineHeight
                objectName: root.objectName + ".terminal"
                dark: root.look.dark
                scrollbackLines: Models.DesktopSettings.scrollbackLines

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
                onOperationError: message => root.terminalOperationError = message || qsTr("Session action failed")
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
                objectName: root.objectName + ".chatProgress"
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
                objectName: root.objectName + ".reconnecting"
            }
            SendingCard {
                anchors.right: parent.right
                anchors.bottom: parent.bottom
                anchors.margins: 10
                width: Math.min(implicitWidth, parent.width - 20)
                sessionId: root.sessionId
                session: root.session
                look: root.look
                objectName: root.objectName + ".file"
            }
            Connections {
                target: Models.Sessions
                function onSendFailed(sessionId: string, message: string) {
                    if (sessionId === root.sessionId)
                        root.terminalOperationError = message;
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
                        objectName: root.objectName + "." + root.absence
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
            objectName: root.objectName + (outside ? ".outside" : ".note")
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
        objectName: root.objectName + ".drop"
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
        id: joinCard

        anchors.top: parent.top
        anchors.right: parent.right
        anchors.topMargin: 46
        anchors.rightMargin: 12
        look: root.look
    }
    KPopover {
        id: operationFailure
        x: Math.max(0, root.width - width - 8)
        y: 40
        transformOrigin: Popup.TopRight
        width: Math.min(360, root.width - 16)
        padding: 16
        contentItem: ColumnLayout {
            spacing: 12
            KReadOnlyText { Layout.fillWidth: true; text: root.terminalOperationError; objectName: root.objectName + ".operationError" }
            KButton {
                text: qsTr("Dismiss")
                compact: true
                objectName: root.objectName + ".operationError.dismiss"
                onClicked: { root.terminalOperationError = ""; operationFailure.close(); }
            }
        }
    }

    KMenu {
        id: context

        KMenuItem {
            enabled: terminal.hasSelection
            iconName: "copy"
            objectName: root.objectName + ".copy"
            text: qsTr("Copy")

            onTriggered: terminal.copySelectionToClipboard()
        }
        KMenuItem {
            enabled: terminal.terminalReady
            iconName: "paste"
            objectName: root.objectName + ".paste"
            text: qsTr("Paste")

            onTriggered: terminal.pasteFromClipboard()
        }
    }
    ClipboardReadDialog {
        id: clipboardRead
        objectName: root.objectName + ".clipboardRead"
        sessionName: root.sessionName

        onAnswered: allowed => terminal.answerClipboardRead(allowed)
    }
    LinkDialog {
        id: linkReview
        objectName: root.objectName + ".linkReview"

        onCopyRequested: target => terminal.copyText(target)
    }
    CloseSessionDialog {
        id: closeConfirmation
        objectName: root.objectName + ".closeConfirmation"
    }
}
