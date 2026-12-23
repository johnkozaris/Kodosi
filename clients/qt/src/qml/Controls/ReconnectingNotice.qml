import Kodosi 1.0
import QtQuick

Capsule {
    id: root

    Accessible.name: label.text
    transform: Translate {
        y: root.shown ? 0 : -8

        Behavior on y { NumberAnimation { duration: KodosiTheme.motionSpring; easing.type: Easing.OutBack; easing.overshoot: KodosiTheme.overshoot } }
    }

    BreathingDot { color: KodosiTheme.glowOrange }
    PlainLabel {
        id: label

        text: qsTr("Reconnecting")
        color: root.look.ink
    }
}
