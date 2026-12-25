import Kodosi 1.0
import QtQuick

/// How many lines a change added and removed.
Row {
    id: root

    required property int added
    required property int removed
    property Look look: KodosiTheme.look

    spacing: 6

    component Count: PlainLabel {
        font.family: "monospace"
        font.pixelSize: KodosiTheme.fontCaption
    }
    Count { text: "+" + root.added; color: root.look.ready }
    Count { text: "−" + root.removed; color: root.look.danger }
}
