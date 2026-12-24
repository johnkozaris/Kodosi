import Kodosi 1.0
import QtQuick
import QtQuick.Controls.Basic

/// Several lines to write in. The model keeps the words as a draft, and what a person types goes out with edited.
TextArea {
    id: root

    property Look look: KodosiTheme.look
    property string draft: ""

    signal edited(string words)

    wrapMode: TextEdit.Wrap
    textFormat: TextEdit.PlainText
    selectByMouse: true
    rightPadding: 10
    background: null
    color: look.ink
    placeholderTextColor: look.inkFaint
    selectionColor: look.accent
    selectedTextColor: look.accentInk
    font.family: KodosiTheme.fontFamily
    font.pixelSize: KodosiTheme.fontBody
    Accessible.name: placeholderText
    ContextMenu.menu: TextMenu { field: root }
    onDraftChanged: {
        if (text !== draft) {
            text = draft;
            cursorPosition = length;
        }
    }
    onTextChanged: if (text !== draft) edited(text)
}
