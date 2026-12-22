pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import QtQuick.Layouts

Raised {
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
    implicitWidth: row.implicitWidth + 24
    implicitHeight: Math.max(KodosiTheme.scaled(30), row.implicitHeight + 12)
    radius: height / 2
    look: KodosiTheme.darkLook
    fill: look.lifted
    elevation: 2
    z: 1
    opacity: leave.running ? 1 : 0
    visible: opacity > 0
    Accessible.role: Accessible.StaticText
    Accessible.name: label.text

    Behavior on opacity { NumberAnimation { duration: KodosiTheme.motionFade } }

    Timer {
        id: leave
        interval: root.copied ? 1500 : 3500
    }
    RowLayout {
        id: row

        anchors.centerIn: parent
        width: Math.max(0, parent.width - 24)
        spacing: 6

        KIcon {
            Layout.preferredWidth: KodosiTheme.scaled(12)
            Layout.preferredHeight: KodosiTheme.scaled(12)
            name: root.copied ? "check" : "warning"
            color: root.copied ? KodosiTheme.darkLook.ready : KodosiTheme.darkLook.ink
        }
        PlainLabel {
            id: label
            Layout.fillWidth: true
            text: root.copied ? qsTr("Copied") : qsTr("Too much text to paste. Try a smaller selection.")
            wrapMode: Text.WordWrap
            color: KodosiTheme.darkLook.ink
            font.pixelSize: KodosiTheme.fontFootnote
        }
    }
}
