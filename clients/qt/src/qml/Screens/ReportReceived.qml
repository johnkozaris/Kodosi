import Kodosi 1.0
import QtQuick
import Kodosi.Models 1.0 as Models

/// Says for a moment that Kodosi got what the person reported.
Row {
    id: root

    property bool shown: false

    visible: opacity > 0
    opacity: shown ? 1 : 0
    onVisibleChanged: if (visible && shown) Accessible.announce(confirmation.text)
    scale: shown ? 1 : 0.9
    spacing: 4

    Behavior on opacity { NumberAnimation { duration: KodosiTheme.motionFade; easing.type: Easing.OutCubic } }
    Behavior on scale { NumberAnimation { duration: KodosiTheme.motionSnappy; easing.type: Easing.OutCubic } }

    Connections {
        function onReported(): void {
            root.shown = true
            reading.restart()
        }

        target: Models.People
    }
    Timer {
        id: reading
        interval: 6000
        onTriggered: root.shown = false
    }
    KIcon {
        anchors.verticalCenter: parent.verticalCenter
        size: KodosiTheme.scaled(12)
        name: "check"
        color: KodosiTheme.ready
    }
    Footnote {
        id: confirmation
        anchors.verticalCenter: parent.verticalCenter
        text: qsTr("Kodosi got your report.")
        color: KodosiTheme.ready
    }
}
