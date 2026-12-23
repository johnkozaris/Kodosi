pragma ComponentBehavior: Bound
pragma Translator: "AgentLauncher"

import Kodosi 1.0
import QtQuick
import QtQuick.Shapes
import Kodosi.Models 1.0 as Models

/// The agents of a computer as the tabs of a window, and the plain terminal at the end.
Item {
    id: root

    required property var agents
    required property string agent
    required property Look look
    property bool showsAll: false

    signal picked(string agent)

    Shape {
        id: tab

        readonly property Item current: root.agent.length === 0 ? shellMark
            : tabs.itemAt(tabsRow.agents.findIndex(entry => entry.id === root.agent))

        visible: current !== null
        x: current ? tabsRow.x + current.x : 0
        y: root.height - height
        width: current ? current.width : 0
        height: 34
        preferredRendererType: Shape.CurveRenderer

        Behavior on x { NumberAnimation { duration: KodosiTheme.motionSpring; easing.type: Easing.OutBack; easing.overshoot: KodosiTheme.overshoot } }
        Behavior on width { NumberAnimation { duration: KodosiTheme.motionSnappy; easing.type: Easing.OutCubic } }

        ShapePath {
            fillColor: root.look.terminal
            strokeColor: "transparent"
            startX: -8
            startY: tab.height
            PathQuad { x: 0; y: tab.height - 8; controlX: 0; controlY: tab.height }
            PathLine { x: 0; y: 9 }
            PathQuad { x: 9; y: 0; controlX: 0; controlY: 0 }
            PathLine { x: tab.width - 9; y: 0 }
            PathQuad { x: tab.width; y: 9; controlX: tab.width; controlY: 0 }
            PathLine { x: tab.width; y: tab.height - 8 }
            PathQuad { x: tab.width + 8; y: tab.height; controlX: tab.width; controlY: tab.height }
        }
    }
    Row {
        id: tabsRow

        readonly property var agents: root.agents.filter(entry => entry.installed || root.showsAll || entry.agent === root.agent)
            .map(entry => ({ id: entry.agent, kind: entry.agent, installed: entry.installed }))
        readonly property int hidden: root.agents.filter(entry => !entry.installed && entry.agent !== root.agent).length

        x: 10
        y: root.height - height
        height: 34
        spacing: 2
        Accessible.role: Accessible.PageTabList
        Accessible.name: qsTr("Agents")

        component Mark: KKey {
            id: mark

            required property var modelData
            readonly property bool selected: modelData.id === root.agent
            readonly property string title: modelData.kind === "shell" ? qsTr("Terminal") : Models.Agents.label(modelData.kind)

            Accessible.name: title
            Accessible.role: Accessible.PageTab
            Accessible.selected: selected
            give: 0.96
            tip: !selected ? modelData.installed ? title : qsTr("%1 is not on this computer").arg(title) : ""
            radius: KodosiTheme.radiusSm
            focusInk: root.look.accent
            height: tabsRow.height
            width: markRow.implicitWidth + (selected ? 24 : 16)
            clip: true

            Behavior on width { NumberAnimation { duration: KodosiTheme.motionSnappy; easing.type: Easing.OutCubic } }
            onSelectedChanged: {
                if (selected && !KodosiTheme.reduceMotion)
                    squash.restart()
            }
            Squash {
                id: squash
                shape: markShape
            }

            contentItem: Item {
                Row {
                    id: markRow
                    anchors.verticalCenter: parent.verticalCenter
                    anchors.verticalCenterOffset: 1
                    x: mark.selected ? 12 : 8
                    spacing: 7

                    AgentMark {
                        anchors.verticalCenter: parent.verticalCenter
                        program: mark.modelData.kind === "shell" ? "" : mark.modelData.kind
                        asleep: !mark.modelData.installed
                        size: 18
                        transform: Scale { id: markShape; origin.x: 9; origin.y: 9 }
                    }
                    PlainLabel {
                        anchors.verticalCenter: parent.verticalCenter
                        visible: mark.selected
                        text: mark.title
                        color: mark.modelData.installed ? root.look.ink : root.look.inkMuted
                        font.weight: Font.DemiBold
                    }
                }
            }
            background: Item {
                Rectangle {
                    x: 0
                    y: 2
                    width: parent.width
                    height: parent.height - 4
                    radius: KodosiTheme.radiusSm
                    color: mark.hovered && !mark.selected ? root.look.bandHover : "transparent"

                    Behavior on color { ColorAnimation { duration: KodosiTheme.motionHover } }
                }
            }
            onClicked: root.picked(modelData.id)
        }

        Repeater {
            id: tabs

            model: tabsRow.agents

            Mark {}
        }
        KKey {
            id: more

            visible: tabsRow.hidden > 0
            Accessible.name: root.showsAll ? qsTr("Hide agents that are not on this computer") : qsTr("Show %1 more agents").arg(tabsRow.hidden)
            tip: Accessible.name
            radius: KodosiTheme.radiusSm
            focusInk: root.look.accent
            width: Math.max(30, folded.implicitWidth + 14)
            height: tabsRow.height
            onClicked: root.showsAll = !root.showsAll

            // The key says what it holds: how many agents are folded away, or the way back.
            contentItem: Item {
                KIcon {
                    anchors.centerIn: parent
                    visible: root.showsAll
                    size: 13
                    name: "chevron-left"
                    color: more.hovered ? root.look.ink : root.look.inkMuted
                }
                Footnote {
                    id: folded

                    anchors.centerIn: parent
                    visible: !root.showsAll
                    text: "+" + tabsRow.hidden
                    color: more.hovered ? root.look.ink : root.look.inkMuted
                    font.weight: Font.DemiBold
                }
            }
            background: Rectangle {
                y: 2
                height: parent.height - 4
                radius: KodosiTheme.radiusSm
                color: more.hovered ? root.look.bandHover : "transparent"
            }
        }
        Item {
            visible: tabsRow.agents.length > 0 || tabsRow.hidden > 0
            width: 9
            height: tabsRow.height

            Rectangle {
                anchors.centerIn: parent
                anchors.verticalCenterOffset: 1
                width: 1
                height: 16
                color: root.look.hairline
            }
        }
        Mark {
            id: shellMark

            modelData: ({ id: "", kind: "shell", installed: true })
        }
    }
}
