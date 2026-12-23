import Kodosi 1.0
import QtQuick

/// Words that someone can select and copy.
TextEdit {
    property Look look: KodosiTheme.look

    textFormat: Text.PlainText
    readOnly: true
    selectByMouse: true
    selectByKeyboard: true
    wrapMode: Text.Wrap
    color: look.ink
    font.family: KodosiTheme.fontFamily
    font.pixelSize: KodosiTheme.fontBody
    selectionColor: look.accent
    selectedTextColor: look.accentInk
}
