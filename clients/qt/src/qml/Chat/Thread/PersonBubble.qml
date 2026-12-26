pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import Kodosi.Models 1.0 as Models

/// A message in its bubble. Over the words of somebody else stands who sent them: a person who is in this session too,
/// another session or a project.
Item {
    id: root

    /// A line of a chat, or a row of the conversation with Dosi.
    required property var line
    property bool mine: true
    property bool noteOpen: false
    property Models.SessionChat chat: null
    property Look look: KodosiTheme.look
    readonly property var relay: line.relay || null
    readonly property string agent: relay?.agent || relay?.agentLabel || ""
    readonly property string agentName: relay?.session || relay?.agentLabel || agent
    readonly property string person: (relay ? relay.person : line.byName) || ""
    readonly property string project: relay?.project || ""
    readonly property int count: relay?.count || 0
    readonly property real senderHeight: KodosiTheme.scaled(agent.length > 0 || project.length > 0 ? 22 : 16)
    readonly property real room: Math.max(0, width - (relay ? 36 : 56))
    readonly property real end: relay ? 15 : 12
    readonly property real bubbleStart: bubble.x

    signal linkActivated(string link)
    signal noteToggled
    signal pictureOpened(string name)

    implicitHeight: column.height
    Accessible.role: Accessible.StaticText
    Accessible.name: mine ? said.words : qsTr("%1: %2").arg(agentName || person, said.words)

    component Note: Caption {
        height: root.senderHeight
        verticalAlignment: Text.AlignVCenter
        color: root.look.inkFaint
    }
    component Chip: TrailChip {
        horizontalPadding: 8
        implicitHeight: KodosiTheme.scaled(22)
        look: root.look
        Accessible.ignored: !enabled
    }

    Column {
        id: column

        width: parent.width
        spacing: 5

        Loader {
            anchors.right: parent.right
            visible: active
            active: !root.mine
            sourceComponent: Flow {
                width: {
                    let wide = -spacing
                    for (let i = 0; i < visibleChildren.length; i++)
                        wide += visibleChildren[i].width + spacing
                    return Math.min(root.room, wide)
                }
                spacing: 6

                Note {
                    text: root.agent.length === 0 ? qsTr("Sent by")
                        : root.person.length > 0 ? qsTr("Sent by %1’s").arg(root.person) : qsTr("Sent by your")
                }
                Chip {
                    visible: root.agent.length > 0
                    enabled: !!(root.relay?.session && root.relay?.sessionId)
                    opens: enabled
                    ink: root.look.ink
                    font.weight: Font.DemiBold
                    text: root.agentName
                    onClicked: Models.SessionOpener.activate(root.relay.sessionId)

                    AgentMark {
                        size: 13
                        program: root.agent
                    }
                }
                Row {
                    visible: root.agent.length === 0 && root.count <= 1
                    height: root.senderHeight
                    spacing: 5

                    PersonAvatar {
                        anchors.verticalCenter: parent.verticalCenter
                        name: root.person
                        key: root.relay ? root.person : root.line.byId || ""
                        size: 15
                    }
                    Caption {
                        anchors.verticalCenter: parent.verticalCenter
                        text: root.person
                        color: root.relay ? root.look.ink : root.look.inkMuted
                        font.weight: Font.DemiBold
                    }
                }
                Chip {
                    visible: root.project.length > 0
                    enabled: false
                    text: root.project

                    ProjectSigil {
                        key: root.project
                        size: 13
                    }
                }
                Note {
                    visible: root.line.at > 0
                    text: new Date(root.line.at).toLocaleTimeString(Qt.locale(), Locale.ShortFormat)
                    font.pixelSize: KodosiTheme.fontCaption2
                }
            }
        }
        Raised {
            id: bubble

            anchors.right: parent.right
            width: said.x + said.width + root.end
            height: said.height + 16
            look: root.look
            fill: root.mine ? root.look.lifted : root.look.raised

            PersonSaid {
                id: said

                x: 12
                y: 8
                line: root.line
                noteOpen: root.noteOpen
                chat: root.chat
                look: root.look
                widest: Math.max(0, root.room - x - root.end)
                onLinkActivated: link => root.linkActivated(link)
                onNoteToggled: root.noteToggled()
                onPictureOpened: name => root.pictureOpened(name)

                Loader {
                    visible: active
                    active: root.count > 1
                    sourceComponent: Column {
                        spacing: 4

                        PlainLabel {
                            width: Math.min(implicitWidth, said.widest)
                            text: qsTr("%1 messages in %2").arg(root.count).arg(root.project)
                            color: root.look.ink
                            font.weight: Font.Medium
                            wraps: true
                        }
                        Footnote {
                            width: Math.min(implicitWidth, said.widest)
                            text: root.person
                            color: root.look.inkMuted
                            wraps: true
                        }
                    }
                }
            }
            Rectangle {
                anchors.right: parent.right
                anchors.rightMargin: 4
                y: 8
                visible: root.relay !== null
                width: 3
                height: said.height
                radius: 1.5
                color: root.agent.length > 0 ? Identity.accountTint(Models.Agents.kind(root.agent), -1)
                    : root.project.length > 0 ? root.look.accent : root.look.hairline
            }
        }
    }
}
