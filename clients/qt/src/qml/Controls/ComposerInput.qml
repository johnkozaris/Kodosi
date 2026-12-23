import QtQuick

/// The words of a message, which Return sends.
KTextArea {
    id: root

    property bool multiline: true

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

    Keys.onReturnPressed: event => root.handleReturn(event)
    Keys.onEnterPressed: event => root.handleReturn(event)
}
