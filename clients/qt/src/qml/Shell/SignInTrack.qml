pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import QtQuick.Layouts
import Kodosi.Models 1.0 as Models

/// The three steps of signing in: you, Kodosi, this computer. A step that is done is lit, the step in
/// work has a turning rim, and the line into it carries the light.
RowLayout {
    id: root

    required property int completed
    required property bool working

    spacing: 0
    objectName: "signIn.progress"
    Accessible.id: objectName
    Accessible.role: Accessible.ProgressBar
    Accessible.name: qsTr("Sign-in progress")
    Accessible.description: qsTr("%1 of 3 steps complete").arg(completed)

    Step { at: 0; iconName: "person.fill"; label: qsTr("You") }
    Line { at: 0 }
    Step { at: 1; iconName: "about"; label: "Kodosi" }
    Line { at: 1 }
    Step {
        at: 2
        iconName: root.completed > 2 ? "check" : Models.Devices.computerIcons[""] || "computer-linux"
        label: qsTr("This computer")
    }

    component Step: ColumnLayout {
        id: node

        required property int at
        required property string iconName
        required property string label
        readonly property bool reached: root.completed > at
        readonly property bool active: root.working && root.completed === at

        Layout.alignment: Qt.AlignTop
        Layout.preferredWidth: 86
        spacing: 8
        Accessible.ignored: true

        Item {
            Layout.alignment: Qt.AlignHCenter
            implicitWidth: 48
            implicitHeight: 48

            Well { anchors.fill: parent; radius: height / 2; visible: !node.reached }
            Raised { anchors.fill: parent; radius: height / 2; fill: KodosiTheme.accent; visible: node.reached }
            LightRim {
                anchors.fill: parent
                anchors.margins: -6
                radius: height / 2
                lineWidth: 2.5
                visible: node.active
            }
            KIcon {
                anchors.centerIn: parent
                width: KodosiTheme.scaled(18)
                height: KodosiTheme.scaled(18)
                name: node.iconName
                color: node.reached ? KodosiTheme.accentInk : node.active ? KodosiTheme.ink : KodosiTheme.inkFaint
            }
        }
        PlainLabel {
            Layout.fillWidth: true
            text: node.label
            color: node.reached || node.active ? KodosiTheme.ink : KodosiTheme.inkFaint
            font.pixelSize: KodosiTheme.fontCaption
            horizontalAlignment: Text.AlignHCenter
            wrapMode: Text.WordWrap
        }
    }
    component Line: Item {
        id: line

        required property int at
        readonly property color lit: root.completed > at ? KodosiTheme.accent : KodosiTheme.alpha(KodosiTheme.ink, 0.13)

        Layout.alignment: Qt.AlignTop
        Layout.topMargin: 23
        implicitWidth: 51
        implicitHeight: 2

        Rectangle {
            x: -10
            width: parent.width + 20
            height: parent.height
            radius: 1
            gradient: Gradient {
                orientation: Gradient.Horizontal
                GradientStop { position: 0; color: line.lit }
                GradientStop {
                    position: 1
                    color: root.completed === line.at + 1 ? KodosiTheme.alpha(KodosiTheme.accent, 0.25) : line.lit
                }
            }
        }
    }
}
