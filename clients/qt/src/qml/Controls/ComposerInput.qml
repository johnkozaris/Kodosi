import QtQuick
import QtQuick.Controls.Basic

TextArea {
    id: root

    property bool multiline: true
    /// The words that the model keeps. What a person types goes out with edited.
    property string draft: ""

    signal submitted()
    signal edited(string words)

    wrapMode: TextEdit.Wrap
    textFormat: TextEdit.PlainText
    rightPadding: 10
    background: null
    Accessible.id: objectName
    onDraftChanged: {
        if (text !== draft) {
            text = draft
            cursorPosition = length
        }
    }
    onTextChanged: if (text !== draft) edited(text)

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
