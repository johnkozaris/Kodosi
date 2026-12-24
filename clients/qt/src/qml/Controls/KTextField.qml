import Kodosi 1.0
import QtQuick
import QtQuick.Controls.Basic

TextField {
    id: root

    property bool compact: false
    property Look look: KodosiTheme.look

    implicitHeight: compact ? KodosiTheme.scaled(26) : KodosiTheme.fieldHeight
    leftPadding: compact ? 10 : 12
    rightPadding: compact ? 10 : 12
    topPadding: compact ? 4 : 7
    bottomPadding: compact ? 4 : 7
    color: enabled ? look.ink : look.inkFaint
    placeholderTextColor: look.inkFaint
    selectionColor: look.accent
    selectedTextColor: look.accentInk
    font.family: KodosiTheme.fontFamily
    font.pixelSize: compact ? KodosiTheme.fontFootnote : KodosiTheme.fontBody
    selectByMouse: true
    ContextMenu.menu: TextMenu { field: root }

    background: Well {
        radius: root.compact ? KodosiTheme.radiusSm : KodosiTheme.radiusMd
        look: root.look
        border.width: root.activeFocus ? 1.5 : 1
        border.color: root.activeFocus ? KodosiTheme.alpha(root.look.accent, 0.75) : edge
    }
}
