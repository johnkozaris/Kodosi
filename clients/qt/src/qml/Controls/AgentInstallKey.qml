import Kodosi 1.0
import QtQuick

/// Installs an agent on a computer, and says so while it does. Machines and Dosi's settings share it.
Row {
    id: root

    /// The launcher of the computer that gets the agent.
    required property var launcher
    required property string agent
    property string identifier: ""
    readonly property var task: (launcher.tasks || ({}))[agent] || ({})
    readonly property bool installing: task.status === "running" && task.kind === "install"

    spacing: 6

    BreathingDot {
        anchors.verticalCenter: parent.verticalCenter
        visible: root.installing
        color: KodosiTheme.glowOrange
    }
    PlainLabel {
        anchors.verticalCenter: parent.verticalCenter
        visible: root.installing
        text: qsTr("Installing…")
        color: KodosiTheme.inkMuted
        font.pixelSize: KodosiTheme.fontFootnote
        objectName: root.identifier + ".busy"
    }
    KButton {
        visible: !root.installing
        compact: true
        variant: KButton.Secondary
        text: qsTr("Install")
        objectName: root.identifier + ".install"
        Accessible.id: objectName
        onClicked: root.launcher.installAgent(root.agent)
    }
}
