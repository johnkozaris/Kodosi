pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import QtQuick.Controls.Basic

Item {
    id: root

    required property var options
    required property string current
    required property string identifier
    property bool bars: false
    property real autoWidth: 0
    readonly property int chosen: options.findIndex(entry => entry.id === current)
    readonly property Item currentItem: chosen >= 0 && chosen < segments.count ? segments.itemAt(chosen) : null
    property int hovered: -1
    readonly property var shown: options[hovered >= 0 ? hovered : chosen] ?? null

    signal picked(string id)

    implicitHeight: 32

    Well {
        anchors.fill: parent
        radius: height / 2
    }
    Raised {
        visible: root.currentItem !== null
        x: root.currentItem ? 3 + root.currentItem.x : 3
        y: 3
        width: root.currentItem ? root.currentItem.width : 0
        height: parent.height - 6
        radius: height / 2

        Behavior on x { NumberAnimation { duration: KodosiTheme.motionSpring; easing.type: Easing.OutBack; easing.overshoot: KodosiTheme.overshoot } }
        Behavior on width { NumberAnimation { duration: KodosiTheme.motionSnappy; easing.type: Easing.OutCubic } }
    }
    Row {
        x: 3
        y: 3
        height: parent.height - 6

        Repeater {
            id: segments

            model: root.options

            AbstractButton {
                id: segment

                required property var modelData
                required property int index
                readonly property bool auto: root.autoWidth > 0 && index === 0
                readonly property bool selected: modelData.id === root.current

                width: auto ? root.autoWidth : (root.width - 6 - root.autoWidth)
                    / Math.max(1, root.options.length - (root.autoWidth > 0 ? 1 : 0))
                height: parent.height
                hoverEnabled: true
                activeFocusOnTab: true
                scale: pressed ? 0.95 : 1
                objectName: root.identifier + "." + (auto ? "menu.default" : modelData.id)
                Accessible.id: objectName
                Accessible.name: modelData.label
                Accessible.description: modelData.detail || ""
                Accessible.role: Accessible.RadioButton
                Accessible.checked: selected
                ToolTip.visible: root.bars && hovered && !auto
                ToolTip.text: modelData.label
                ToolTip.delay: Tip.delay

                Behavior on scale { NumberAnimation { duration: KodosiTheme.motionHover; easing.type: Easing.OutCubic } }

                onHoveredChanged: {
                    if (hovered)
                        root.hovered = index
                    else if (root.hovered === index)
                        root.hovered = -1
                }
                onClicked: root.picked(modelData.id)

                contentItem: Item {
                    PlainLabel {
                        anchors.fill: parent
                        visible: segment.auto || !root.bars
                        horizontalAlignment: Text.AlignHCenter
                        verticalAlignment: Text.AlignVCenter
                        text: segment.modelData.label
                        color: segment.selected ? (segment.modelData.caution === true ? KodosiTheme.caution : KodosiTheme.ink) : KodosiTheme.inkMuted
                        font.pixelSize: KodosiTheme.fontCaption
                        font.weight: Font.DemiBold
                        elide: Text.ElideRight
                    }
                    Rectangle {
                        anchors.horizontalCenter: parent.horizontalCenter
                        anchors.bottom: parent.bottom
                        anchors.bottomMargin: 6
                        visible: root.bars && !segment.auto
                        width: 6
                        height: 5 + 11 * (segment.index - 1) / Math.max(root.options.length - 2, 1)
                        radius: 1.5
                        color: segment.index <= root.chosen ? KodosiTheme.accent : KodosiTheme.alpha(KodosiTheme.ink, 0.22)

                        Behavior on color { ColorAnimation { duration: KodosiTheme.motionSnappy } }
                    }
                }
                background: Rectangle {
                    radius: height / 2
                    color: "transparent"
                    border.width: segment.visualFocus ? 1.5 : 0
                    border.color: KodosiTheme.accentStrong
                }
            }
        }
    }
}
