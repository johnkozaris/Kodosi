pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import QtQuick.Controls.Basic
import Kodosi.Models 1.0 as Models

/// Answers what Dosi asks about a session, in the first line of its tile.
Row {
    id: root

    /// Nothing while the keys leave.
    required property var question
    required property real room
    readonly property bool brief: !!question && question.multiple !== true && question.options.length <= 3
        && question.options.every(option => option.length <= 12)
    readonly property real optionsWidth: face.implicitWidth + spacing + options.implicitWidth
    readonly property real answerWidth: face.implicitWidth + spacing + answer.implicitWidth
    readonly property real widest: brief ? optionsWidth : answerWidth
    readonly property real narrowest: faceKey.implicitWidth
    readonly property string form: brief && room >= optionsWidth ? "options" : room >= answerWidth ? "answer" : "face"

    spacing: 4
    Accessible.role: Accessible.Grouping
    Accessible.name: question ? question.question : ""

    DosiFace {
        id: face

        anchors.verticalCenter: parent.verticalCenter
        visible: root.form !== "face"
        size: 16
        mood: "asking"

        HoverHandler { id: faceHover }
        ToolTip.visible: faceHover.hovered
        ToolTip.text: root.question ? root.question.question : ""
        ToolTip.delay: Tip.delay
    }
    KButton {
        id: answer

        anchors.verticalCenter: parent.verticalCenter
        visible: !!root.question && root.form === "answer"
        compact: true
        variant: KButton.Tinted
        text: qsTr("Answer")
        onClicked: Models.Dosi.openConversation()
    }
    Row {
        id: options

        anchors.verticalCenter: parent.verticalCenter
        visible: root.form === "options"
        spacing: root.spacing

        Repeater {
            model: root.brief ? root.question.options : []

            KButton {
                required property string modelData

                anchors.verticalCenter: parent.verticalCenter
                compact: true
                text: modelData
                onClicked: Models.Dosi.answer(root.question.item, [modelData])
            }
        }
    }
    KKey {
        id: faceKey

        anchors.verticalCenter: parent.verticalCenter
        visible: root.form === "face"
        implicitWidth: KodosiTheme.scaled(26)
        implicitHeight: KodosiTheme.scaled(26)
        give: 0.9
        tip: root.question ? root.question.question : ""
        underlined: true
        Accessible.name: answer.text
        Accessible.description: tip
        onClicked: Models.Dosi.openConversation()

        contentItem: Item {
            DosiFace {
                anchors.centerIn: parent
                size: 16
                mood: "asking"
            }
        }
        background: Item {
            Fade {
                anchors.fill: parent
                shown: faceKey.hovered
                sourceComponent: Bezel {
                    radius: KodosiTheme.radiusXs
                    quiet: true
                    pressed: faceKey.pressed
                    fill: KodosiTheme.look.buttonFace(true)
                }
            }
        }
    }
}
