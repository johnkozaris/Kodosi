pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import QtQuick.Controls.Basic

/// The sections of Settings. Each keeps its picture and its word in a place that does not move, and the
/// chosen one rises. Where the words do not fit side by side, the bar takes two rows.
Item {
    id: root

    /// Each section has `value`, `key` for its identifier, `label` and `icon`.
    required property var sections
    required property int current
    readonly property int chosen: sections.findIndex(section => section.value === current)
    readonly property real widestWord: {
        let widest = 0;
        for (let index = 0; index < cells.count; ++index)
            widest = Math.max(widest, (cells.itemAt(index) as Cell)?.wordWidth ?? 0);
        return widest;
    }
    readonly property int columns: cellWidth(sections.length) >= widestWord + 2 * wordInset ? sections.length : Math.ceil(sections.length / 2)
    readonly property int rows: Math.ceil(sections.length / columns)
    readonly property real cellHeight: Math.max(50, cells.itemAt(0)?.implicitHeight ?? 0)
    readonly property real wordInset: 4
    readonly property real gap: 2
    readonly property real inset: 3
    property real thumbColumn: chosen % columns
    property real thumbRow: Math.floor(chosen / columns)

    signal picked(int value)

    function cellWidth(count: int): real {
        return (width - 2 * inset - (count - 1) * gap) / count;
    }

    implicitHeight: 2 * inset + rows * cellHeight + (rows - 1) * gap
    Accessible.role: Accessible.PageTabList

    Behavior on thumbColumn { NumberAnimation { duration: KodosiTheme.motionSpring; easing.type: Easing.OutBack; easing.overshoot: KodosiTheme.overshoot } }
    Behavior on thumbRow { NumberAnimation { duration: KodosiTheme.motionSnappy; easing.type: Easing.OutCubic } }

    component Cell: AbstractButton {
        id: cell

        required property var modelData
        required property int index
        readonly property bool selected: root.chosen === index
        readonly property real wordWidth: word.implicitWidth

        x: root.inset + (index % root.columns) * (width + root.gap)
        y: root.inset + Math.floor(index / root.columns) * (height + root.gap)
        width: root.cellWidth(root.columns)
        height: root.cellHeight
        implicitHeight: face.implicitHeight + 18
        objectName: "panel.settings." + modelData.key
        Accessible.id: objectName
        Accessible.name: modelData.label
        Accessible.role: Accessible.PageTab
        Accessible.selected: selected
        activeFocusOnTab: true
        hoverEnabled: true
        ToolTip.text: modelData.label
        ToolTip.visible: hovered && word.truncated
        ToolTip.delay: Tip.delay

        contentItem: Item {
            Column {
                id: face

                anchors.centerIn: parent
                spacing: 6

                KIcon {
                    anchors.horizontalCenter: parent.horizontalCenter
                    width: KodosiTheme.scaled(16)
                    height: KodosiTheme.scaled(16)
                    name: cell.modelData.icon
                    solid: cell.selected
                    color: cell.selected ? KodosiTheme.accentStrong : word.color
                }
                PlainLabel {
                    id: word

                    anchors.horizontalCenter: parent.horizontalCenter
                    width: Math.min(implicitWidth, cell.width - 2 * root.wordInset)
                    text: cell.modelData.label
                    color: cell.selected || cell.hovered ? KodosiTheme.ink : KodosiTheme.inkMuted
                    font.pixelSize: KodosiTheme.fontCaption
                    font.weight: Font.Medium
                    elide: Text.ElideRight

                    Behavior on color { ColorAnimation { duration: KodosiTheme.motionHover } }
                }
            }
        }
        background: Rectangle {
            radius: KodosiTheme.radiusTile
            color: "transparent"
            border.width: cell.visualFocus ? 1.5 : 0
            border.color: KodosiTheme.accentStrong
        }

        onClicked: root.picked(modelData.value)
    }

    Well {
        anchors.fill: parent
        radius: KodosiTheme.radiusTile + root.inset
    }
    Raised {
        visible: root.chosen >= 0
        x: root.inset + root.thumbColumn * (width + root.gap)
        y: root.inset + root.thumbRow * (height + root.gap)
        width: root.cellWidth(root.columns)
        height: root.cellHeight
        radius: KodosiTheme.radiusTile
    }
    Repeater {
        id: cells

        model: root.sections

        Cell {}
    }
}
