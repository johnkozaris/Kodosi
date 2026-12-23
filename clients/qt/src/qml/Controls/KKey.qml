import Kodosi 1.0
import QtQuick
import QtQuick.Controls.Basic

/// A plain key. It shows that the keyboard is on it, gives way under a press and says its tip on hover.
AbstractButton {
    id: root

    property string tip: ""
    /// The scale under a press.
    property real give: 1
    /// The corners of the ring that shows the keyboard, as far away from the background as the gap.
    property real radius: KodosiTheme.radiusXs
    property real focusGap: 0
    property color focusInk: KodosiTheme.accentStrong
    /// Shows the keyboard as a line in the key instead of the ring.
    property bool underlined: false
    property color fill: "transparent"

    hoverEnabled: true
    scale: pressed ? give : 1
    ToolTip.text: tip
    ToolTip.visible: hovered && tip.length > 0
    ToolTip.delay: Tip.delay

    Behavior on scale { NumberAnimation { duration: KodosiTheme.motionHover; easing.type: Easing.OutCubic } }

    background: Rectangle {
        radius: root.radius
        color: root.fill

        Behavior on color { ColorAnimation { duration: KodosiTheme.motionHover } }
    }

    Rectangle {
        x: root.leftInset - root.focusGap
        y: root.topInset - root.focusGap
        z: 1
        width: root.width - root.leftInset - root.rightInset + 2 * root.focusGap
        height: root.height - root.topInset - root.bottomInset + 2 * root.focusGap
        visible: root.visualFocus && !root.underlined
        radius: root.radius
        color: "transparent"
        border.width: 1.5
        border.color: root.focusInk
    }
    KFocusIndicator {
        z: 1
        active: root.visualFocus && root.underlined
        color: root.focusInk
    }
}
