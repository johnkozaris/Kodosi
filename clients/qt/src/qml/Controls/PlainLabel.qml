import Kodosi 1.0
import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts

/// Words on one line, which end in dots where the room ends.
Label {
    /// The words fill the width and go on in the next line.
    property bool wraps: false

    Layout.fillWidth: wraps
    color: KodosiTheme.ink
    font.family: KodosiTheme.fontFamily
    font.pixelSize: KodosiTheme.fontBody
    textFormat: Text.PlainText
    elide: Text.ElideRight
    wrapMode: wraps ? Text.Wrap : Text.NoWrap
}
