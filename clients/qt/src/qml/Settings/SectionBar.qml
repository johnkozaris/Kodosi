pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import QtQuick.Controls.Basic

/// The sections of Settings in one line: each with its picture beside its word, the chosen one raised.
/// Where the line does not fit, the bar takes two rows of cells of one size.
Item {
    id: root

    /// Each section has `value`, `key` for its identifier, `label` and `icon`.
    required property var sections
    required property int current
    readonly property int chosen: sections.findIndex(section => section.value === current)
    readonly property Item chosenCell: chosen >= 0 && chosen < cells.count ? cells.itemAt(chosen) : null
    readonly property real gap: 2
    readonly property real inset: 2
    readonly property real cellHeight: KodosiTheme.scaled(24)
    /// The width of the bar when every cell is as wide as its picture and word.
    readonly property real line: {
        let total = 2 * inset + Math.max(0, cells.count - 1) * gap;
        for (let index = 0; index < cells.count; ++index)
            total += (cells.itemAt(index) as Cell)?.natural ?? 0;
        return total;
    }
    readonly property bool wraps: line > width
    readonly property int columns: wraps ? Math.ceil(sections.length / 2) : sections.length
    readonly property int rows: Math.ceil(sections.length / columns)
    readonly property real evenWidth: (width - 2 * inset - (columns - 1) * gap) / columns

    signal picked(int value)

    implicitHeight: 2 * inset + rows * cellHeight + (rows - 1) * gap
    Accessible.role: Accessible.PageTabList

    component Cell: AbstractButton {
        id: cell

        required property var modelData
        required property int index
        readonly property bool selected: root.chosen === index
        readonly property real natural: KodosiTheme.scaled(12) + face.spacing + word.implicitWidth + 16
        readonly property real before: {
            let total = 0;
            for (let earlier = 0; earlier < index; ++earlier)
                total += (cells.itemAt(earlier) as Cell)?.natural ?? 0;
            return total;
        }

        x: root.inset + (root.wraps ? (index % root.columns) * (root.evenWidth + root.gap) : before + index * root.gap)
        y: root.inset + (root.wraps ? Math.floor(index / root.columns) * (height + root.gap) : 0)
        width: root.wraps ? root.evenWidth : natural
        height: root.cellHeight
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
            Row {
                id: face

                anchors.centerIn: parent
                spacing: 4

                KIcon {
                    anchors.verticalCenter: parent.verticalCenter
                    width: KodosiTheme.scaled(12)
                    height: KodosiTheme.scaled(12)
                    name: cell.modelData.icon
                    solid: cell.selected
                    color: cell.selected ? KodosiTheme.accentStrong : word.color
                }
                PlainLabel {
                    id: word

                    anchors.verticalCenter: parent.verticalCenter
                    width: Math.min(implicitWidth, Math.max(0, cell.width - 16 - KodosiTheme.scaled(12) - face.spacing))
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
            radius: height / 2
            color: "transparent"
            border.width: cell.visualFocus ? 1.5 : 0
            border.color: KodosiTheme.accentStrong
        }

        onClicked: root.picked(modelData.value)
    }

    Well {
        width: root.wraps ? root.width : root.line
        height: root.implicitHeight
        radius: Math.min(height / 2, KodosiTheme.radiusLg)
    }
    Raised {
        visible: root.chosenCell !== null
        x: root.chosenCell?.x ?? 0
        y: root.chosenCell?.y ?? 0
        width: root.chosenCell?.width ?? 0
        height: root.cellHeight
        radius: height / 2

        Behavior on x { enabled: !root.wraps; NumberAnimation { duration: KodosiTheme.motionSpring; easing.type: Easing.OutBack; easing.overshoot: KodosiTheme.overshoot } }
        Behavior on width { enabled: !root.wraps; NumberAnimation { duration: KodosiTheme.motionSnappy; easing.type: Easing.OutCubic } }
    }
    Repeater {
        id: cells

        model: root.sections

        Cell {}
    }
}
