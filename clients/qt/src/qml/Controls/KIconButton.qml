pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick

KKey {
    id: root

    required property string glyph
    /// Stands beside the icon where there is room for it.
    property string word: ""
    property int size: 28
    property bool active: false
    property bool open: false
    property bool destructive: false
    property Look terminalLook: null
    readonly property Look look: terminalLook ?? KodosiTheme.look
    property color glyphColor: look.inkMuted
    readonly property color ink: look.ink
    readonly property bool lit: hovered && enabled

    implicitWidth: word.length > 0 ? face.implicitWidth + 16 : size
    implicitHeight: size
    radius: Math.min(KodosiTheme.radiusMd, size * 0.32)
    give: 0.95
    tip: open || word.length > 0 ? "" : Accessible.name
    focusInk: look.accentStrong
    Accessible.selected: active

    contentItem: Item {
        Row {
            id: face

            anchors.centerIn: parent
            spacing: 5

            KIcon {
                id: sign

                anchors.verticalCenter: parent.verticalCenter
                size: Math.round(root.size * 0.52)
                name: root.glyph
                solid: root.active
                color: !root.enabled ? KodosiTheme.mix(root.look.inkFaint, root.terminalLook ? root.look.terminal : root.look.surface, 0.35)
                    : root.lit && root.destructive ? root.look.danger
                    : root.active ? root.look.accentStrong
                    : root.lit || root.open ? root.ink
                    : root.glyphColor
            }
            Footnote {
                anchors.verticalCenter: parent.verticalCenter
                visible: text.length > 0
                text: root.word
                color: sign.color
                font.weight: Font.Medium
            }
        }
    }
    background: Item {
        Fade {
            anchors.fill: parent
            shown: root.active || root.open
            duration: KodosiTheme.motionSnappy
            sourceComponent: Raised {
                radius: root.radius
                look: root.look
                fill: root.terminalLook ? root.look.lifted : root.look.raised
            }
        }
        Fade {
            anchors.fill: parent
            shown: root.lit && !root.active && !root.open
            sourceComponent: Bezel {
                radius: root.radius
                quiet: true
                look: root.look
                pressed: root.pressed
                fill: root.lit && root.destructive ? root.look.dangerSoft
                    : root.terminalLook ? KodosiTheme.mix(root.look.lifted, root.look.ink, 0.1) : root.look.buttonFace(true)
            }
        }
    }
}
