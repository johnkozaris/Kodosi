import Kodosi 1.0
import QtQuick

/// Offers names after an @ at the cursor of a text box, and puts the chosen one in.
QtObject {
    id: root

    required property TextEdit editor
    required property var targets
    property string selfId: ""
    property bool offers: editor.activeFocus
    readonly property string query: offers ? Mentions.queryAt(editor) : ""
    readonly property var list: query === dismissed ? [] : Mentions.suggestions(query, targets, selfId)
    property int highlighted: 0
    property string dismissed: ""

    onQueryChanged: {
        highlighted = 0
        dismissed = ""
    }

    function move(step: int): bool {
        if (list.length === 0)
            return false
        highlighted = (Math.min(highlighted, list.length - 1) + step + list.length) % list.length
        return true
    }
    function complete(): bool {
        if (list.length === 0)
            return false
        pick(list[Math.min(highlighted, list.length - 1)])
        return true
    }
    function pick(target: var): void {
        Mentions.insertAt(editor, target)
        // A longer name can begin with this one.
        dismissed = query
    }
    function dismiss(): bool {
        if (list.length === 0)
            return false
        dismissed = query
        return true
    }
    function begin(): void {
        if (Mentions.queryAt(editor).length === 0) {
            const before = editor.text.slice(0, editor.cursorPosition)
            editor.insert(editor.cursorPosition, before.length === 0 || /\s$/.test(before) ? "@" : " @")
        }
        dismissed = ""
        editor.forceActiveFocus()
    }
}
