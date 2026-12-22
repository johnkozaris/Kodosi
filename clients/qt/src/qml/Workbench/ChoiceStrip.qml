pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick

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

            KKey {
                id: segment

                required property var modelData
                required property int index
                readonly property bool auto: root.autoWidth > 0 && index === 0
                readonly property bool selected: modelData.id === root.current

                width: auto ? root.autoWidth : (root.width - 6 - root.autoWidth)
                    / Math.max(1, root.options.length - (root.autoWidth > 0 ? 1 : 0))
                height: parent.height
                give: 0.95
                radius: height / 2
                objectName: root.identifier + "." + (auto ? "menu.default" : modelData.id)
                Accessible.name: modelData.label
                Accessible.description: modelData.detail || ""
                Accessible.role: Accessible.RadioButton
                Accessible.checked: selected
                tip: root.bars && !auto ? modelData.label : ""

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
            }
        }
    }
}
