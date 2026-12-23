import Kodosi 1.0
import QtQuick
import QtQuick.Layouts
import Kodosi.Models 1.0 as Models

Item {
    id: root

    /// The sessions are not here yet, and why.
    readonly property bool loading: Models.Sessions.authorityState === Models.Sessions.Loading && Models.Sessions.count === 0
    readonly property bool failed: Models.Sessions.authorityState === Models.Sessions.Failed && Models.Sessions.count === 0
    readonly property bool pending: loading || failed

    signal resumeRequested

    function focusLauncher(): bool {
        if (!launcher.visible)
            return false
        launcher.focusPrompt()
        return true
    }

    EmptyState {
        anchors.centerIn: parent
        width: Math.min(420, parent.width - 48)
        visible: root.failed
        title: qsTr("The sessions did not load")
        message: Models.Sessions.authorityError
        art: Well {
            width: 52
            height: 52
            KIcon { anchors.centerIn: parent; size: 22; name: "warning"; color: KodosiTheme.caution }
        }

        KButton {
            variant: KButton.Primary
            iconName: "refresh"
            text: qsTr("Try again")
            onClicked: Models.AppState.refresh()
        }
    }
    ColumnLayout {
        anchors.centerIn: parent
        visible: root.loading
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
