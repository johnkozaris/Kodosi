pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick

/// What a session says at a glance: it asks, it is done, it failed, or something in it changed.
Item {
    id: root

    property var session: null
    property real size: 14
    property color backing: "transparent"
    property Look look: KodosiTheme.look
    readonly property string form: session?.sign ?? ""
    readonly property color tint: form === "done" ? look.ready : form === "failed" ? look.caution : look.accent
    readonly property string label: session?.signLabel ?? ""
    property bool ready: false
    property bool instant: false

    implicitWidth: size + 5
    implicitHeight: size + 5
    visible: form.length > 0
    Accessible.role: Accessible.StaticText
    Accessible.name: label
    Accessible.ignored: !visible

    Component.onCompleted: ready = true

    Loader {
        anchors.fill: parent
        active: root.form.length > 0
        sourceComponent: Item {
            id: sign

            readonly property string form: root.form
            property real drawn: 1

            function appear(): void {
                arrive.stop()
                wave.stop()
                draw.stop()
                glyph.scale = 1
                glyph.rotation = 0
                drawn = 1
                if (!root.ready || root.instant || KodosiTheme.reduceMotion || form.length === 0)
                    return
                arrive.restart()
                if (form === "hand")
                    wave.restart()
                if (form === "done")
                    draw.restart()
            }

            onFormChanged: appear()
            Component.onCompleted: appear()

            Rectangle {
                anchors.fill: parent
                radius: width / 2
                color: root.backing
            }
            Loader {
                anchors.centerIn: parent
                active: sign.form === "changed"
                sourceComponent: BreathingDot { size: Math.round(root.size * 0.6) }
            }
            Item {
                id: glyph
                anchors.centerIn: parent
                width: root.size
                height: root.size
                visible: sign.form !== "changed"
                transformOrigin: Item.Bottom

                Item {
                    width: glyph.width * sign.drawn
                    height: glyph.height
                    clip: true

                    KIcon {
                        width: glyph.width
                        height: glyph.height
                        name: sign.form === "done" ? "check" : sign.form === "failed" ? "warning" : sign.form === "hand" ? "wave"
                            : sign.form === "question" ? "ask" : sign.form
                        solid: true
                        color: root.tint
                    }
                }
            }
            NumberAnimation { id: arrive; target: glyph; property: "scale"; from: 0.6; to: 1; duration: KodosiTheme.motionSpring; easing.type: Easing.OutBack; easing.overshoot: KodosiTheme.overshoot }
            NumberAnimation { id: draw; target: sign; property: "drawn"; from: 0; to: 1; duration: 320; easing.type: Easing.OutCubic }
            SequentialAnimation {
                id: wave
                NumberAnimation { target: glyph; property: "rotation"; to: -18; duration: 130; easing.type: Easing.OutQuad }
                NumberAnimation { target: glyph; property: "rotation"; to: 14; duration: 170; easing.type: Easing.InOutQuad }
                NumberAnimation { target: glyph; property: "rotation"; to: -8; duration: 150; easing.type: Easing.InOutQuad }
                NumberAnimation { target: glyph; property: "rotation"; to: 0; duration: 150; easing.type: Easing.OutQuad }
            }
        }
    }
}
