pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import QtQuick.Layouts
import Kodosi.Models 1.0 as Models

/// The helpers that the agent started and that still work.
ChatActivitySection {
    id: root

    required property Models.SessionChat chat
    required property var session
    /// The helpers whose last words show.
    property var saying: []

    signal linkActivated(link: string)

    list: chat.helpers
    title: qsTr("%n helpers work", "", list.length)
    hint: open ? qsTr("Hide the helpers") : qsTr("Show the helpers")
    summary: RowLayout {
        spacing: 7

        KIcon {
            size: KodosiTheme.scaled(11)
            name: "agents"
            color: root.look.inkMuted
        }
        Footnote {
            Layout.fillWidth: true
            text: root.title
            color: root.look.inkMuted
        }
        FoldTriangle { size: KodosiTheme.scaled(11); open: root.open; color: root.look.inkFaint }
    }
    Column {
        width: parent.width
        visible: root.open
        leftPadding: 2
        bottomPadding: 6
        spacing: 8

        Repeater {
            model: Models.KeyedList { values: root.open ? root.list : [] }

            KKey {
                id: helper

                required property var modelData
                readonly property string name: modelData.name || ""
                readonly property string task: modelData.task || ""
                readonly property int steps: modelData.steps ?? 0
                readonly property var doing: modelData.doing || null
                readonly property string said: modelData.said || ""
                readonly property string saidWords: modelData.saidWords || ""
                readonly property bool says: root.saying.includes(modelData.id)
                readonly property string stepWords: qsTr("%n steps", "", steps)

                width: parent.width - 2
                implicitHeight: helperRow.implicitHeight
                enabled: said.length > 0
                hoverEnabled: enabled
                activeFocusOnTab: enabled
                Accessible.role: enabled ? Accessible.Button : Accessible.StaticText
                Accessible.name: [name.length > 0 && task.length > 0 ? name + " · " + task : name + task, doing ? doing.target : "",
                    steps > 0 ? stepWords : "", says ? saidWords : ""].filter(part => part.length > 0).join(", ")
                Accessible.description: !enabled ? "" : says ? qsTr("Hide what the helper said") : qsTr("Show what the helper said")
                tip: Accessible.description
                focusGap: 3
                focusInk: root.look.accentStrong
                onClicked: root.saying = says ? root.saying.filter(key => key !== modelData.id) : root.saying.concat([modelData.id])

                contentItem: Row {
                    id: helperRow

                    spacing: 8

                    AgentMark {
                        size: 18
                        program: root.chat.facts.agent || root.session.program || ""
                        account: root.session.programAccount ?? -1
                        working: true
                    }
                    Column {
                        width: helper.width - 26
                        spacing: 2

                        Row {
                            width: parent.width

                            Footnote {
                                id: kindWords

                                width: Math.min(implicitWidth, parent.width)
                                visible: helper.name.length > 0
                                text: helper.name
                                color: root.look.ink
                                font.weight: Font.DemiBold
                            }
                            Footnote {
                                width: Math.max(0, parent.width - (kindWords.visible ? kindWords.width : 0))
                                visible: helper.task.length > 0
                                text: helper.name.length > 0 ? " " + helper.task : helper.task
                                color: helper.name.length > 0 ? root.look.inkMuted : root.look.ink
                            }
                        }
                        Row {
                            width: parent.width
                            visible: helper.doing !== null || helper.steps > 0
                            spacing: 6

                            KIcon {
                                anchors.verticalCenter: parent.verticalCenter
                                visible: helper.doing !== null
                                width: KodosiTheme.scaled(15)
                                height: KodosiTheme.scaled(11)
                                name: helper.doing ? helper.doing.icon || "tools" : "tools"
                                color: root.look.inkFaint
                            }
                            Caption {
                                anchors.verticalCenter: parent.verticalCenter
                                visible: helper.doing !== null
                                width: Math.max(0, Math.min(implicitWidth, parent.width - 27 - stepsWords.implicitWidth))
                                text: helper.doing ? helper.doing.target : ""
                                color: root.look.inkMuted
                                font.family: "monospace"
                                elide: Text.ElideMiddle
                            }
                            Caption {
                                id: stepsWords

                                anchors.verticalCenter: parent.verticalCenter
                                visible: helper.steps > 0
                                text: helper.stepWords
                                color: root.look.inkFaint
                                font.features: { "tnum": 1 }
                            }
                        }
                        HelperWords {
                            width: parent.width
                            topPadding: 2
                            said: helper.says ? helper.said : ""
                            look: root.look
                            onLinkActivated: link => root.linkActivated(link)
                        }
                    }
                }
            }
        }
    }
}
