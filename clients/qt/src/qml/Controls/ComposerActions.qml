pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import QtQuick.Controls.Basic

Item {
    id: root

    required property string identifier
    required property bool ready
    property Look look: KodosiTheme.look
    property bool busy: false
    property bool stops: false
    property string sendLabel: qsTranslate("SendKey", "Send")
    property string stopHint: ""
    signal send()
    signal stop()

    implicitWidth: 30
    implicitHeight: 30

    // Keep distinct press targets. Only the current action accepts input during a fade.
    component Action: AbstractButton {
        id: key

        required property bool stopping
        readonly property bool current: root.stops === stopping

        anchors.fill: parent
        enabled: current && (stopping || root.ready)
        visible: opacity > 0
        opacity: current ? 1 : 0
        hoverEnabled: true
        activeFocusOnTab: true
        scale: pressed ? 0.95 : 1
        objectName: root.identifier + (stopping ? ".stop" : ".send")
        Accessible.id: objectName
        Accessible.ignored: !current
        Accessible.name: stopping ? qsTranslate("StopKey", "Stop") : root.sendLabel
        ToolTip.visible: hovered && enabled
        ToolTip.text: stopping && root.stopHint ? root.stopHint : Accessible.name
        ToolTip.delay: Tip.delay

        Behavior on opacity { NumberAnimation { duration: KodosiTheme.motionSnappy } }
        Behavior on scale { NumberAnimation { duration: KodosiTheme.motionHover; easing.type: Easing.OutCubic } }

        background: Item {
            Rectangle {
                anchors.fill: parent
                visible: !key.stopping
                radius: KodosiTheme.radiusMd
                color: KodosiTheme.alpha(root.look.ink, 0.06)
            }
            Bezel {
                anchors.fill: parent
                quiet: key.stopping
                look: root.look
                pressed: key.pressed
                fill: key.stopping ? look.buttonFace(key.hovered) : key.hovered ? look.accentHover : look.accent
                opacity: key.stopping || root.ready ? 1 : 0

                Behavior on opacity { NumberAnimation { duration: KodosiTheme.motionSnappy } }
            }
            Rectangle {
                anchors.fill: parent
                anchors.margins: -2
                radius: KodosiTheme.radiusMd
                color: "transparent"
                border.width: key.visualFocus ? 1.5 : 0
                border.color: root.look.accentStrong
            }
        }
        contentItem: Item {
            KIcon {
                anchors.centerIn: parent
                width: 14
                height: 14
                name: key.stopping ? "stop" : "send"
                solid: key.stopping
                color: key.stopping ? root.look.ink : root.ready ? root.look.accentInk : root.look.inkFaint
            }
        }
    }

    Action {
        stopping: true
        onClicked: root.stop()
    }
    Action {
        stopping: false
        onClicked: root.send()
    }
    Loader {
        anchors.fill: parent
        anchors.margins: -4
        opacity: root.busy && !root.stops ? 1 : 0
        active: opacity > 0
        enabled: false
        sourceComponent: LightRim { radius: KodosiTheme.radiusMd + 4 }

        Behavior on opacity { NumberAnimation { duration: KodosiTheme.motionFade } }
    }
}
