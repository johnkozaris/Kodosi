import Kodosi 1.0
import QtQuick

/// One line to write in, for a row that is a field as a whole.
TextInput {
    id: root

    property string placeholderText: ""

    selectByMouse: true
    clip: true
    color: KodosiTheme.ink
    selectionColor: KodosiTheme.accent
    selectedTextColor: KodosiTheme.accentInk
    font.family: KodosiTheme.fontFamily
    font.pixelSize: KodosiTheme.fontBody
    Accessible.name: placeholderText
    Accessible.role: readOnly ? Accessible.StaticText : Accessible.EditableText

    PlainLabel {
        visible: root.text.length === 0
        text: root.placeholderText
        color: KodosiTheme.inkFaint
        font.pixelSize: root.font.pixelSize
    }
}
