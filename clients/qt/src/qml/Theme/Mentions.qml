pragma Singleton

import Kodosi 1.0
import QtQuick
import Kodosi.Models 1.0 as Models

QtObject {
    readonly property string terminalLink: "kodosi-mention://terminal/"
    readonly property int mostChips: 256

    function targets(members: var, sessionIds: var): var {
        const list = []
        for (const member of members) {
            const name = member.displayName || member.handle
            if (name)
                list.push({ id: member.userId, name: name, detail: "@" + member.handle, kind: "person", program: "", handle: member.handle || "" })
        }
        for (const id of sessionIds) {
            const session = Models.Sessions.of(id).fields
            if (session.name)
                list.push({ id: id, name: session.name, detail: session.hostLabel || "", kind: "terminal", program: session.program || "" })
        }
        return list
    }

    function peerTargets(peers: var): var {
        return peers.map(peer => ({ id: peer.terminal, name: peer.name, detail: peer.place, kind: "terminal", program: peer.agent }))
    }

    function wordCharacter(character: string): bool {
        return character.toLowerCase() !== character.toUpperCase() || /[0-9_]/.test(character)
    }

    function said(text: string, targets: var): var {
        const names = targets.map(target => target.handle ? [target.name, target.handle] : [target.name])
        return Models.Markdown.said(text, names).map(part => ({ text: part.text, html: part.html,
            target: part.mention >= 0 ? targets[part.mention] || null : null }))
    }

    function plain(parts: var): string {
        return parts.map(part => part.text).join("")
    }

    function mentions(parts: var, userId: string): bool {
        return parts.some(segment => segment.target && segment.target.kind === "person" && segment.target.id === userId)
    }

    function tint(target: var, selfId: string, look: Look): color {
        if (target.kind === "person")
            return target.id === selfId ? look.accentStrong : KodosiTheme.mix(Identity.personTint(target.id), look.ink, 0.25)
        const kind = Models.Agents.kind(target.program || "")
        return kind === "shell" ? look.accentStrong : KodosiTheme.mix(Identity.kindTint(kind), look.ink, 0.2)
    }

    function html(parts: var, selfId: string, look: Look): string {
        return "<span style=\"white-space:pre-wrap\">" + parts.map(segment => {
            if (!segment.target)
                return segment.html
            const style = "color:" + tint(segment.target, selfId, look) + ";font-weight:600;text-decoration:none"
            const word = Qt.escapeHtml(segment.text).replace(/ /g, "&nbsp;")
            return segment.target.kind === "terminal" && segment.target.id
                ? "<a style=\"" + style + "\" href=\"" + terminalLink + Qt.escapeHtml(segment.target.id) + "\">" + word + "</a>"
                : "<span style=\"" + style + "\">" + word + "</span>"
        }).join("") + "</span>"
    }

    function terminal(link: string): string {
        return link.startsWith(terminalLink) ? link.substring(terminalLink.length) : ""
    }

    function chips(parts: var, selfId: string, look: Look): var {
        const result = []
        let at = 0
        for (const segment of parts) {
            if (result.length === mostChips)
                break
            if (segment.target)
                result.push({ start: at, end: at + segment.text.length, color: tint(segment.target, selfId, look) })
            at += segment.text.length
        }
        return result
    }

    function queryAt(field: TextEdit): string {
        if (field.selectionStart !== field.selectionEnd)
            return ""
        const pos = field.cursorPosition
        const start = Math.max(0, pos - 42)
        const window = field.text.slice(start, pos)
        const rel = window.lastIndexOf("@")
        if (rel < 0)
            return ""
        const at = start + rel
        if (at > 0 && wordCharacter(field.text[at - 1]))
            return ""
        const fragment = window.substring(rel + 1)
        return fragment.length > 40 || fragment.indexOf("\n") >= 0 || fragment.split(" ").length > 3 ? "" : "@" + fragment
    }

    function insertAt(field: TextEdit, target: var): void {
        const query = queryAt(field)
        const before = field.text.slice(0, field.cursorPosition - query.length)
        const after = field.text.slice(field.cursorPosition)
        const gap = query.length > 0 || before.length === 0 || /\s$/.test(before) ? "" : " "
        const words = before + gap + "@" + target.name
        const spaced = after.length === 0 || wordCharacter(after[0])
        field.text = words + (spaced ? " " : "") + after
        field.cursorPosition = words.length + (spaced || /^\s/.test(after) ? 1 : 0)
        field.forceActiveFocus()
    }

    function suggestions(query: string, targets: var, selfId: string): var {
        if (query.length === 0)
            return []
        const needle = query.substring(1).toLowerCase()
        const candidates = targets.filter(target => target.id !== selfId)
        const starting = candidates.filter(target => target.name.toLowerCase().startsWith(needle))
        return starting.concat(candidates.filter(target => !target.name.toLowerCase().startsWith(needle)
            && target.name.toLowerCase().includes(needle))).slice(0, 6)
    }
}
