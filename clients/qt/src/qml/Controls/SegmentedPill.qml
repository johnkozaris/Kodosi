pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts
import Kodosi.Models 1.0 as Models

Item {
    id: root

    property var options: []
    property var currentValue
    property bool compact: false
    /// For a switch between the sections of a page: the chosen section's picture takes the accent.
    property bool warm: false
    /// Where there is no room for every word, only the chosen option keeps its word.
    property bool terse: false
    property bool symbolic: false
    property real radius: height / 2
    property Look look: KodosiTheme.look
    property string identifier: "segment"
    readonly property int currentIndex: {
        for (let index = 0; index < options.length; ++index) {
            if (options[index].value === currentValue)
                return index
        }
        return -1
    }
    readonly property Item currentItem: currentIndex >= 0 && items.count > currentIndex ? items.itemAt(currentIndex) : null

    signal activated(var value)

    implicitHeight: symbolic ? (compact ? 28 : 34) : KodosiTheme.scaled(compact ? 28 : 34)
    implicitWidth: row.implicitWidth + 6
    Accessible.role: Accessible.PageTabList

    Well {
        anchors.fill: parent
        radius: root.radius
        look: root.look
    }
    Raised {
        visible: root.currentItem !== null
        look: root.look
        x: root.currentItem ? row.x + root.currentItem.x : 0
        y: 3
        width: root.currentItem ? root.currentItem.width : 0
        height: root.height - 6
        radius: Math.max(0, root.radius - 3)

        Behavior on x { NumberAnimation { duration: KodosiTheme.motionSpring; easing.type: Easing.OutBack; easing.overshoot: KodosiTheme.overshoot } }
        Behavior on width { enabled: !root.terse; NumberAnimation { duration: KodosiTheme.motionSnappy; easing.type: Easing.OutCubic } }
    }
    Row {
        id: row
        x: 3
        y: 3
        height: root.height - 6

        Models.KeyedList {
            id: optionList
            key: "value"
            values: root.options
        }
        Repeater {
            id: items
            model: optionList

            AbstractButton {
                id: option

                required property var modelData
                required property int index
                readonly property bool selected: root.currentIndex === index

                objectName: root.identifier + "." + modelData.value
                Accessible.id: objectName
                Accessible.name: modelData.label
                Accessible.description: modelData.count > 0 ? String(modelData.count) : ""
                Accessible.role: Accessible.PageTab
                Accessible.selected: selected
                activeFocusOnTab: true
                hoverEnabled: true
                height: row.height
                width: content.implicitWidth + (root.symbolic ? 20 : root.compact || root.warm ? 22 : 28)
                ToolTip.text: modelData.label
                ToolTip.visible: (root.symbolic || root.terse && !selected) && hovered
                ToolTip.delay: Tip.delay

                Behavior on width { enabled: root.terse; NumberAnimation { duration: KodosiTheme.motionSnappy; easing.type: Easing.OutCubic } }

                contentItem: Item {
                    clip: true
                    RowLayout {
                        id: content
                        anchors.verticalCenter: parent.verticalCenter
                        x: root.symbolic ? 10 : root.compact || root.warm ? 11 : 14
                        spacing: 6

                        ProgressRing {
                            visible: option.modelData.progress !== undefined
                            Layout.preferredWidth: 14
                            Layout.preferredHeight: 14
                            progress: option.modelData.progress || 0
                            track: KodosiTheme.alpha(root.look.ink, 0.16)
                        }
                        KIcon {
                            visible: !!option.modelData.icon && option.modelData.progress === undefined
                            Layout.preferredWidth: root.symbolic ? 13 : KodosiTheme.scaled(13)
                            Layout.preferredHeight: root.symbolic ? 13 : KodosiTheme.scaled(13)
                            name: option.modelData.icon || ""
                            solid: option.selected
                            color: root.warm && option.selected ? root.look.accentStrong : label.color
                        }
                        Text {
                            id: label
                            visible: !root.symbolic && (!root.terse || option.selected)
                            text: option.modelData.label
                            textFormat: Text.PlainText
                            color: !root.enabled ? root.look.inkFaint : option.selected || option.hovered ? root.look.ink : root.look.inkMuted
                            font.family: KodosiTheme.fontFamily
                            font.pixelSize: root.compact || root.warm ? KodosiTheme.fontFootnote : KodosiTheme.fontBody
                            font.weight: option.selected && !root.warm ? Font.DemiBold : Font.Medium

                            Behavior on color { ColorAnimation { duration: KodosiTheme.motionHover } }
                        }
                        RollingText {
                            visible: option.modelData.count > 0
                            text: String(option.modelData.count ?? "")
                            color: root.look.inkFaint
                            font.pixelSize: KodosiTheme.fontFootnote
                            font.weight: Font.Medium
                        }
                    }
                }
                background: Rectangle {
                    radius: Math.max(0, root.radius - 3)
                    color: "transparent"
                    border.width: option.visualFocus ? 1.5 : 0
                    border.color: root.look.accentStrong
                }

                BreathingDot {
                    x: option.width - width - 3
                    y: 3
                    size: 6
                    color: root.look.glowOrange
                    visible: option.modelData.fresh === true && !option.selected
                }

                onClicked: root.activated(modelData.value)
            }
        }
    }
}
