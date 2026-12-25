import Kodosi 1.0
import QtQuick
import QtQuick.Controls.Basic

/// What an agent thinks or thought. A long thought scrolls in its box.
Well {
    id: root

    required property var thoughts

    signal linkActivated(string link)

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
            text: Prose.styled(Mentions.html(Mentions.said(root.thoughts.join("\n\n"), []), "", root.look), root.look)
            textFormat: Text.RichText
            color: root.look.inkMuted
            font.pixelSize: KodosiTheme.fontFootnote
            look: root.look
            onLinkActivated: link => root.linkActivated(link)

            HoverHandler { cursorShape: words.hoveredLink.length > 0 ? Qt.PointingHandCursor : Qt.IBeamCursor }
        }
    }
}
