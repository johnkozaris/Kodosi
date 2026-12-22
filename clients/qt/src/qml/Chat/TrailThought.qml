import Kodosi 1.0
import QtQuick
import QtQuick.Controls.Basic

/// What an agent thought. A long thought scrolls in its box.
Well {
    id: root

    required property var thoughts

    implicitHeight: Math.min(160, words.implicitHeight + 18)

    Flickable {
        anchors.fill: parent
        anchors.margins: 9
        contentWidth: width
        contentHeight: words.implicitHeight
        clip: true
        boundsBehavior: Flickable.StopAtBounds
        ScrollBar.vertical: KScrollBar {}

        KReadOnlyText {
            id: words

            width: parent.width
            text: root.thoughts.join("\n\n")
            color: root.look.inkMuted
            font.pixelSize: KodosiTheme.fontFootnote
            selectionColor: root.look.accent
        }
    }
}
