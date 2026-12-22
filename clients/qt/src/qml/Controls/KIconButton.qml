import Kodosi 1.0
import QtQuick

KKey {
    id: root

    required property string glyph
    property int size: 28
    property bool active: false
    property bool open: false
    property bool destructive: false
    property Look terminalLook: null
    readonly property Look look: terminalLook ?? KodosiTheme.look
    property color glyphColor: look.inkMuted
    readonly property color ink: look.ink
    readonly property bool lit: hovered && enabled

    implicitWidth: size
    implicitHeight: size
    radius: Math.min(KodosiTheme.radiusMd, size * 0.32)
    give: 0.95
    tip: open ? "" : Accessible.name
    focusInk: look.accentStrong
    Accessible.selected: active

    contentItem: Item {
        KIcon {
            anchors.centerIn: parent
            size: Math.round(root.size * 0.52)
            name: root.glyph
            solid: root.active
            color: !root.enabled ? KodosiTheme.mix(root.look.inkFaint, root.terminalLook ? root.look.terminal : root.look.surface, 0.35)
                : root.lit && root.destructive ? root.look.danger
                : root.active ? root.look.accentStrong
                : root.lit || root.open ? root.ink
                : root.glyphColor
        }
    }
    background: Item {
        Raised {
            anchors.fill: parent
            radius: root.radius
            look: root.look
            fill: root.terminalLook ? root.look.lifted : root.look.raised
            opacity: root.active || root.open ? 1 : 0
            visible: opacity > 0

            Behavior on opacity { NumberAnimation { duration: KodosiTheme.motionSnappy; easing.type: Easing.OutCubic } }
        }
        Bezel {
            anchors.fill: parent
            radius: root.radius
            quiet: true
            look: root.look
            pressed: root.pressed
            fill: root.lit && root.destructive ? root.look.dangerSoft
                : root.terminalLook ? KodosiTheme.mix(root.look.lifted, root.look.ink, 0.1) : root.look.buttonFace(true)
            opacity: root.lit && !root.active && !root.open ? 1 : 0
            visible: opacity > 0

            Behavior on opacity { NumberAnimation { duration: KodosiTheme.motionHover } }
        }
    }
}
