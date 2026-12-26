pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import Kodosi.Models 1.0 as Models

/// The chat with the agent of a session.
ThreadView {
    id: root

    signal tapped
    signal linkActivated(string link)
    signal fileRequested(string key)
    signal pictureOpened(string name)

    required property Models.SessionChat chat
    required property var session
    required property string agent
    required property string program
    required property var canvasFiles

    function rowHits(line: var, needle: string): var {
        const has = text => !!text && String(text).toLowerCase().includes(needle)
        if (line.kind === "work") {
            const hits = []
            for (const thought of line.reasoning || []) {
                if (has(thought)) {
                    hits.push(line.id + ".thought")
                    break
                }
            }
            for (const entry of line.railEntries || []) {
                if (entry.kind === "fileBatch") {
                    for (const f of entry.files || []) {
                        if (has(f.path) || (f.lines || []).some(d => has(d.text))) {
                            hits.push(entry.id + ":" + (f.id || f.path || ""))
                            break
                        }
                    }
                } else if (entry.kind === "step") {
                    const detail = entry.detail || {}
                    const words = [entry.words, entry.name, entry.target, detail.command, detail.text,
                        detail.server, detail.tool, detail.input, detail.output, detail.error]
                    for (const child of detail.children || [])
                        words.push(child.name, child.model, child.text)
                    for (const f of detail.files || []) {
                        words.push(f.path)
                        for (const diff of f.lines || [])
                            words.push(diff.text)
                    }
                    for (const pair of detail.pairs || [])
                        words.push(pair.question, pair.answer)
                    if (words.some(has))
                        hits.push(entry.id)
                }
            }
            return hits
        }
        const words = [line.text, line.name, line.error, line.byName, line.summary, line.fromNote?.name, ...(line.files || [])]
        if (line.relay)
            words.push(line.relay.person, line.relay.agentLabel, line.relay.session, line.relay.project)
        for (const source of line.sources || [])
            words.push(source.label, source.url)
        return words.some(has) ? [line.id || ""] : has(line.fromNote?.text) ? [line.id + ".note"] : []
    }
    function revealHit(line: var, target: string): void {
        if (line.kind === "work") {
            chat.thread.open(line.id)
            if (target === line.id + ".thought") {
                chat.thread.open(target)
            } else if (target) {
                chat.thread.open(line.id + ".rail")
                const batch = line.railEntries?.find(entry => entry.kind === "fileBatch" && target.startsWith(entry.id + ":"))
                chat.thread.open(batch?.id ?? target)
            }
        } else if (line.kind === "reasoning" || line.kind === "sources" || target === line.id + ".note") {
            chat.thread.open(target)
        }
    }
    thread: chat.thread
    hitsOf: rowHits
    reveal: revealHit
    draftable: shown && chat.canWrite && !chat.answering
    draft: chat.draft
    keyLook: look
    column: Math.min(760, width - 28)
    Accessible.name: agent
    onChatChanged: open(chat.reading)

    list.filled: chat.loaded && chat.thread.count > 0
    list.cacheBuffer: shown ? height : 0
    list.header: Item {
        width: 1
        height: 6
    }
    list.footer: Item {
        width: 1
        height: 16
    }
    list.delegate: ChatRow {
        side: (root.width - root.column) / 2
        look: root.look
        chat: root.chat
        session: root.session
        agent: root.agent
        program: root.program
        canvasFiles: root.canvasFiles
        shown: root.shown
        foundPart: root.foundPart
        locating: root.locating
        onHeld: root.list.hold()
        onPartFound: part => root.centre(part)
        onLinkActivated: link => root.linkActivated(link)
        onFileRequested: key => root.fileRequested(key)
        onPictureOpened: name => root.pictureOpened(name)
    }

    Connections {
        function onReadingChanged() {
            root.chat.reading = root.list.reading ?? {};
        }

        target: root.list
    }
    Connections {
        function onConversationChanged() {
            root.open(null);
        }

        target: root.chat
    }
    TapHandler {
        // Behind the list it would hear nothing, because the list takes each press.
        parent: root.list
        onTapped: root.tapped()
    }
    AgentMark {
        anchors.centerIn: parent
        size: 40
        program: root.program
        account: root.session.programAccount ?? -1
        working: false
        opacity: root.chat.empty ? 1 : 0
        visible: opacity > 0

        Behavior on opacity { NumberAnimation { duration: KodosiTheme.motionFade } }
    }
}
