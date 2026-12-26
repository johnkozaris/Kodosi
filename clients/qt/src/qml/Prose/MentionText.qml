pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick

TextEdit {
    id: root

    property var parts: []
    property string selfId: ""
    property Look look: KodosiTheme.look
    readonly property var chips: root.parts.some(part => part.target) ? Mentions.chips(root.parts, root.selfId, root.look) : []

    textFormat: TextEdit.RichText
    readOnly: true
    selectByMouse: true
    wrapMode: TextEdit.Wrap
    color: root.look.ink
    font.family: KodosiTheme.fontFamily
    font.pixelSize: KodosiTheme.fontBody
    selectionColor: root.look.accent
    selectedTextColor: root.look.accentInk

    /// Where a letter stands. The words can wrap at another width later, so it asks again then.
    function placeOf(letter: int): rect {
        const laidOut = root.length > 0 && root.width > 0 && root.contentHeight > 0
        return laidOut ? root.positionToRectangle(letter) : Qt.rect(0, 0, 0, 0)
    }

    HoverHandler { cursorShape: root.hoveredLink.length > 0 ? Qt.PointingHandCursor : Qt.IBeamCursor }
    Repeater {
        model: root.chips

        Rectangle {
            required property var modelData
            readonly property rect head: root.placeOf(modelData.start)
            readonly property rect tail: root.placeOf(modelData.end)

            z: -1
            x: head.x - 3
            y: head.y
            width: tail.x - head.x + 6
            height: head.height
            radius: 5
            visible: head.y === tail.y && tail.x > head.x
            color: KodosiTheme.alpha(modelData.color, 0.18)
        }
    }
}
