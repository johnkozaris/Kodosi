pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import QtQuick.Layouts
import Kodosi.Models 1.0 as Models

FocusScope {
    id: root

    signal focused
    signal terminalRequested

    required property string sessionId
    required property bool shown
    required property var session
    required property Look look
    property Models.SessionChat watched: null
    property bool presenting: false
    readonly property Models.SessionChat chat: Models.Chats.chat(sessionId)
    readonly property string writer: chat.facts.agent || session.program || ""
    readonly property string agent: Models.Agents.label(writer)
    /// What had the keyboard here is gone or off, as a key that did its work. What someone types next is a message.
    readonly property bool rested: Window.activeFocusItem === root
    readonly property var shownFiles: ((session.canvas || {}).items || []).filter(file => !file.missing
        && !!file.key && file.key !== "browser" && file.key !== "screen").map(file => file.key)

    function focusComposer(): void {
        dock.focusComposer()
    }
    function takeRestedKeys(): void {
        if (rested)
            focusComposer()
    }
    function find(): void {
        thread.find()
    }
    function follow(): void {
        const next = sessionId ? chat : null
        if (watched === next && presenting === shown)
            return
        if (next)
            next.watch(shown)
        if (watched)
            watched.unwatch(presenting)
        watched = next
        presenting = shown
    }
    function open(link: string): void {
        const terminal = Mentions.terminal(link)
        const shown = terminal.length > 0 ? "" : Models.Canvas.shownAt(root.sessionId, link)
        if (terminal.length > 0)
            Models.SessionOpener.activate(terminal)
        else if (shown.length > 0)
            root.reveal(shown)
        else
            Models.Links.follow(link, Identity.otherComputer(root.session))
    }
    function reveal(file: string): void {
        Models.Canvas.reveal(root.sessionId, file)
        Models.AppState.openCanvas(root.sessionId)
    }
    function peer(terminal: string): var {
        return Mentions.peerTargets(root.chat.peers).find(target => target.id === terminal) || null
    }

    Accessible.role: Accessible.Pane
    Accessible.name: qsTr("Chat")

    onActiveFocusChanged: {
        if (activeFocus)
            focused()
    }
    onRestedChanged: if (rested) Qt.callLater(takeRestedKeys)
    onChatChanged: {
        follow()
        chat.showFiles(shownFiles)
    }
    onShownFilesChanged: chat.showFiles(shownFiles)
    onShownChanged: follow()
    Component.onCompleted: {
        follow()
        chat.showFiles(shownFiles)
    }
    Component.onDestruction: {
        if (watched)
            watched.unwatch(presenting)
    }

    ColumnLayout {
        anchors.fill: parent
        spacing: 0

        ChatThread {
            id: thread

            Layout.fillWidth: true
            Layout.fillHeight: true
            chat: root.chat
            shown: root.shown
            session: root.session
            look: root.look
            agent: root.agent
            program: root.writer
            canvasFiles: root.shownFiles

            onTapped: root.focused()
            onLinkActivated: link => root.open(link)
            onFileRequested: key => {
                if (root.shownFiles.includes(key))
                    root.reveal(key)
            }
            onPictureOpened: name => (viewer.made() as ChatPictureViewer).show(name)
            onFindEnded: dock.focusComposer()
            onDraftWritten: words => {
                if (!root.shown || !root.chat.canWrite || root.chat.answering)
                    return
                root.chat.write(words, true)
                dock.focusComposer()
            }
        }
        ChatDock {
            id: dock

            Layout.fillWidth: true
            Layout.maximumHeight: root.height
            chat: root.chat
            session: root.session
            sessionId: root.sessionId
            look: root.look
            agent: root.agent
            room: root.height
            onSent: thread.toEnd()
            onTerminalRequested: root.terminalRequested()
            onLinkActivated: link => root.open(link)
            onPictureOpened: name => (viewer.made() as ChatPictureViewer).show(name)
        }
    }
    DropArea {
        id: fileDrop

        anchors.fill: parent
        anchors.margins: 6
        enabled: root.chat.canWrite && !root.chat.answering
        keys: ["text/uri-list"]

        onDropped: drop => {
            drop.accept(Qt.CopyAction)
            root.chat.attachments.addFiles(drop.urls)
            dock.focusComposer()
        }

        DropSlot {
            anchors.fill: parent
            shown: fileDrop.containsDrag
            radius: KodosiTheme.radiusLg
        }
    }
    SessionDropArea {
        id: chatDrop

        anchors.fill: parent
        anchors.margins: 6
        radius: KodosiTheme.radiusLg
        enabled: root.chat.canWrite && root.chat.peers.length > 0

        onEntered: drag => drag.accepted = root.peer(drag.getDataAsString("application/x-kodosi-session")) !== null
        onSessionDropped: (id, at) => {
            const target = root.peer(id)
            if (!target)
                return
            const menu = dropMenu.made() as ChatPeerMenu
            menu.target = target
            Qt.callLater(() => menu.popup(chatDrop, at.x, at.y))
        }
    }
    Later {
        id: viewer
        sourceComponent: ChatPictureViewer {
            chat: root.chat
            look: root.look
        }
    }
    Later {
        id: dropMenu
        sourceComponent: ChatPeerMenu {
            titled: true
            onMentionChosen: target => dock.mention(target)
            onHandOffChosen: target => {
                if (root.chat.handOff(target.id))
                    thread.toEnd()
            }
        }
    }
}
