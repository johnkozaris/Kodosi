import Kodosi 1.0
import QtQuick
import QtQuick.Layouts
import Kodosi.Models 1.0 as Models

Item {
    id: root

    /// The sessions are not here yet, and this computer is about to hear of them.
    readonly property bool pending: !Models.Sessions.listed && Models.Sessions.count === 0 && Models.Account.online

    signal resumeRequested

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
        onResumeRequested: root.resumeRequested()
    }
}
