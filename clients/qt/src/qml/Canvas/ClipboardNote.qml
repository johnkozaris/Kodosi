import Kodosi 1.0
import QtQuick

/// Says for a moment what became of a copy or a paste.
Capsule {
    id: root

    property bool copied: false

    function show(success: bool): void {
        copied = success
        leave.restart()
        Accessible.announce(label.text)
    }

    anchors.horizontalCenter: parent.horizontalCenter
    anchors.bottom: parent.bottom
    anchors.bottomMargin: 10
    width: Math.max(0, Math.min(implicitWidth, parent.width - 16))
    look: KodosiTheme.darkLook
    z: 1
    shown: leave.running
    Accessible.name: label.text

    Timer {
        id: leave
        interval: root.copied ? 1500 : 3500
    }
    KIcon {
        size: KodosiTheme.scaled(12)
        name: root.copied ? "check" : "warning"
        color: root.copied ? root.look.ready : root.look.ink
    }
    Footnote {
        id: label
        text: root.copied ? qsTr("Copied") : qsTr("That paste is too large, so Kodosi did not send it.")
        wraps: true
        color: root.look.ink
    }
}
