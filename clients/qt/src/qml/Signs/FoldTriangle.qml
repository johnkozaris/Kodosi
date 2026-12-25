import Kodosi 1.0
import QtQuick

/// Points down while the part it belongs to is open.
KIcon {
    property bool open: false

    size: KodosiTheme.scaled(10)
    name: "disclosure"
    color: KodosiTheme.inkFaint
    rotation: open ? 90 : 0

    Behavior on rotation { NumberAnimation { duration: KodosiTheme.motionSnappy; easing.type: Easing.OutCubic } }
}
