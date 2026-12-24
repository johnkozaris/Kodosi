import Kodosi 1.0
import QtQuick
import QtQuick.Layouts

/// What the stage shows without a session: the launcher.
Item {
    id: root

    required property bool pending

    function focusLauncher(): bool {
        if (!launcher.visible)
            return false
        launcher.focusPrompt()
        return true
    }

    ColumnLayout {
        anchors.centerIn: parent
        visible: root.pending
        spacing: 14

        CursorBlock { Layout.alignment: Qt.AlignHCenter; Layout.preferredWidth: 12; Layout.preferredHeight: 22; blinks: visible }
        ShimmerText {
            Layout.alignment: Qt.AlignHCenter
            text: qsTr("Loading")
            active: visible
            color: KodosiTheme.inkMuted
            font.pixelSize: KodosiTheme.fontFootnote
        }
    }
    AgentLauncher {
        id: launcher
        anchors.horizontalCenter: parent.horizontalCenter
        y: Math.max(40, parent.height / 2 - 150)
        width: Math.min(560, parent.width - 48)
        visible: !root.pending
        centered: true
    }
}
