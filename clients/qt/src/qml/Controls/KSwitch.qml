import Kodosi 1.0
import QtQuick
import QtQuick.Controls.Basic

/// A switch that shows the value it is given and asks for a change. It keeps no value of its own,
/// so it cannot disagree with what is saved.
Switch {
    id: root

    property bool on: false

    signal switched(bool wanted)

    checked: on
    onToggled: {
        const wanted = checked;
        checked = Qt.binding(() => root.on);
        root.switched(wanted);
    }

    implicitWidth: 38
    implicitHeight: 22
    padding: 0
    Accessible.id: objectName

    indicator: Rectangle {
        width: 38
        height: 22
        radius: 11
        color: root.checked ? KodosiTheme.accent : KodosiTheme.well
        border.width: root.visualFocus ? 1.5 : 1
        border.color: root.visualFocus ? KodosiTheme.accentStrong : KodosiTheme.alpha(KodosiTheme.hairline, 0.7)

        Behavior on color { ColorAnimation { duration: KodosiTheme.motionFade } }

        Raised {
            x: root.checked ? parent.width - width - 3 : 3
            y: 3
            width: 16
            height: 16
            radius: 8
            fill: root.checked ? KodosiTheme.accentInk : KodosiTheme.isDark ? KodosiTheme.inkMuted : KodosiTheme.raised
            rim: false

            Behavior on x { NumberAnimation { duration: KodosiTheme.motionSpring; easing.type: Easing.OutBack; easing.overshoot: KodosiTheme.overshoot } }
        }
    }
    contentItem: Item {}
}
