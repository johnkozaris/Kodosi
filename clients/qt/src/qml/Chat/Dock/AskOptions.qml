pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick

/// The answers that an agent offers to one of its questions.
Item {
    id: root

    required property var options
    required property bool multiple
    required property var chosen
    required property Look look

    /// The place of an answer.
    signal picked(option: int)
    /// Somebody went to this answer with the keyboard.
    signal reached(option: Item)

    implicitHeight: list.implicitHeight + 6

    Well {
        anchors.fill: parent
        radius: KodosiTheme.radiusMd
        look: root.look
    }
    Column {
        id: list

        x: 3
        y: 3
        width: parent.width - 6
        spacing: 2

        Repeater {
            model: root.options

            KKey {
                id: option

                required property var modelData
                required property int index
                readonly property bool on: root.chosen.indexOf(index) >= 0

                width: list.width
                implicitHeight: Math.max(28, words.implicitHeight + 14)
                give: 0.98
                radius: KodosiTheme.radiusMd - 3
                focusInk: root.look.accentStrong
                Accessible.role: root.multiple ? Accessible.CheckBox : Accessible.RadioButton
                Accessible.name: modelData.label
                Accessible.description: modelData.description
                Accessible.checked: on
                onVisualFocusChanged: if (visualFocus) root.reached(option)
                onClicked: root.picked(index)

                background: Item {
                    Raised {
                        anchors.fill: parent
                        radius: KodosiTheme.radiusMd - 3
                        look: root.look
                        fill: root.look.raised
                        opacity: option.on ? 1 : 0
                        visible: opacity > 0

                        Behavior on opacity { NumberAnimation { duration: KodosiTheme.motionSnappy } }
                    }
                    Rectangle {
                        anchors.fill: parent
                        radius: KodosiTheme.radiusMd - 3
                        color: KodosiTheme.alpha(root.look.ink, option.hovered && !option.on ? 0.05 : 0)
                    }
                }
                contentItem: Item {
                    Column {
                        id: words

                        x: 11
                        anchors.verticalCenter: parent.verticalCenter
                        width: parent.width - 22 - (root.multiple ? 20 : 0)
                        spacing: 2

                        PlainLabel {
                            width: parent.width
                            text: option.modelData.label
                            color: option.on ? root.look.ink : root.look.inkMuted
                            font.weight: Font.DemiBold
                            wraps: true
                        }
                        Footnote {
                            width: parent.width
                            visible: text.length > 0
                            text: option.modelData.description
                            color: root.look.inkFaint
                            wraps: true
                            maximumLineCount: 3
                        }
                    }
                    KIcon {
                        anchors.right: parent.right
                        anchors.rightMargin: 8
                        anchors.verticalCenter: parent.verticalCenter
                        visible: root.multiple
                        size: 16
                        name: option.on ? "done" : "circle"
                        solid: option.on
                        color: option.on ? root.look.accent : root.look.inkFaint
                    }
                }
            }
        }
    }
}
