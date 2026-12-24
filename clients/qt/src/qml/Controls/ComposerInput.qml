import QtQuick
import QtQuick.Controls.Basic

/// The words of a message, which Return sends.
KTextArea {
    id: root

    property bool multiline: true
    /// What takes the files and pictures that someone pastes. Words go into the text.
    property var attachments: null

    signal submitted()

    function handleReturn(event: KeyEvent): void {
        if (multiline && (event.modifiers & Qt.AltModifier)) {
            // TextArea handles Shift+Return itself, but ignores Alt+Return.
            if (selectionStart !== selectionEnd)
                remove(selectionStart, selectionEnd)
            insert(cursorPosition, "\n")
        } else if (multiline && (event.modifiers & Qt.ShiftModifier)) {
            event.accepted = false
        } else {
            submitted()
        }
    }

    ContextMenu.menu: TextMenu {
        field: root
        attachments: root.attachments
    }
    Keys.onPressed: event => {
        if (event.matches(StandardKey.Paste))
            event.accepted = root.attachments?.paste() ?? false
    }
    Keys.onReturnPressed: event => root.handleReturn(event)
    Keys.onEnterPressed: event => root.handleReturn(event)
}
