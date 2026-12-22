pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick

KKey {
    id: chip

    /// What stands before the words, for example the mark of an agent.
    default property alias sign: signs.data
    property Look look: KodosiTheme.look
    property bool active: false
    property bool caution: false
    property bool opens: false
    property var change: null
    property color ink: caution ? look.caution : active ? look.ink : look.inkMuted

    horizontalPadding: 10
    implicitHeight: KodosiTheme.scaled(26)
    radius: height / 2
    focusInk: look.accentStrong
    font.family: KodosiTheme.fontFamily
    font.pixelSize: KodosiTheme.fontCaption
    background: Raised {
        radius: height / 2
        look: chip.look
        fill: chip.active || chip.hovered ? chip.look.lifted : chip.look.raised
    }
    contentItem: Row {
        spacing: 5

        Rectangle {
            visible: chip.caution
            anchors.verticalCenter: parent.verticalCenter
            width: 6
            height: 6
            radius: 3
            color: chip.look.caution
        }
        Row {
            id: signs

            anchors.verticalCenter: parent.verticalCenter
        }
        PlainLabel {
            anchors.verticalCenter: parent.verticalCenter
            text: chip.text
            color: chip.ink
            font: chip.font
        }
        ChangeCount {
            visible: chip.change !== null
            anchors.verticalCenter: parent.verticalCenter
            added: chip.change?.added ?? 0
            removed: chip.change?.removed ?? 0
            look: chip.look
        }
        KIcon {
            visible: chip.opens
            anchors.verticalCenter: parent.verticalCenter
            size: KodosiTheme.scaled(9)
            name: "open"
            color: chip.look.inkFaint
        }
    }
}
