import Kodosi 1.0
import QtQuick

/// What a helper said last, on a few lines.
Text {
    property string said: ""
    required property Look look

    visible: said.length > 0
    text: Prose.styled(said, look)
    textFormat: Text.RichText
    wrapMode: Text.Wrap
    maximumLineCount: 6
    elide: Text.ElideRight
    color: look.inkMuted
    linkColor: look.accentStrong
    font.family: KodosiTheme.fontFamily
    font.pixelSize: KodosiTheme.fontFootnote
}
