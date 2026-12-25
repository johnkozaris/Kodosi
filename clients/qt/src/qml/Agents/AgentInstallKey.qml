import Kodosi 1.0
import QtQuick

/// Installs an agent on a computer, and says so while it does. Machines and Dosi's settings share it.
Row {
    id: root

    /// The launcher of the computer that gets the agent.
    required property var launcher
    required property var agent
    readonly property bool installing: agent.task?.kind === "install" && !agent.task.failure

    spacing: 6

    BreathingDot {
        anchors.verticalCenter: parent.verticalCenter
        visible: root.installing
        color: KodosiTheme.glowOrange
    }
    Footnote {
        anchors.verticalCenter: parent.verticalCenter
        visible: root.installing
        text: qsTr("Installing…")
    }
    KButton {
        visible: !root.installing
        compact: true
        variant: KButton.Secondary
        text: qsTr("Install")
        onClicked: root.launcher.setUp(root.agent.agent, "install")
    }
}
