import Kodosi 1.0
import QtQuick

/// A layer that fades in and out. It is there only while it can be seen.
Loader {
    id: root

    property bool shown: false
    property int duration: KodosiTheme.motionHover

    active: opacity > 0
    opacity: shown ? 1 : 0

    Behavior on opacity { NumberAnimation { duration: root.duration; easing.type: Easing.OutCubic } }
}
