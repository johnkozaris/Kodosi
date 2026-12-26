pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import Kodosi.Models 1.0 as Models

/// A message from someone else: a person who is in this session too, or a relay from another session or a project.
Item {
    id: root

    signal linkActivated(string link)
    signal noteToggled
    signal pictureOpened(string name)

    required property var line
    required property bool noteOpen
    required property Models.SessionChat chat
    required property Look look
    required property bool pointed
    readonly property var relay: line.relay || null
    readonly property string agent: relay?.agent || relay?.agentLabel || ""
    readonly property string agentName: relay?.session || relay?.agentLabel || agent
    readonly property string person: (relay ? relay.person : line.byName) || ""
    readonly property string project: relay?.project || ""
    readonly property int count: relay?.count || 0
    readonly property string text: line.text || ""
    readonly property var parts: Mentions.said(text, line.mentions || [])
    readonly property real room: Math.max(0, width - (relay ? 36 : 48))

    implicitHeight: column.implicitHeight
    Accessible.role: Accessible.StaticText
    Accessible.name: qsTr("%1: %2").arg(agentName || person, (handed.item as ChatHandOff)?.words ?? Mentions.plain(parts))

    component Note: Caption {
        height: head.tall
        verticalAlignment: Text.AlignVCenter
        color: root.look.inkFaint
    }
    component Chip: TrailChip {
        horizontalPadding: 8
        implicitHeight: KodosiTheme.scaled(22)
        look: root.look
        Accessible.ignored: !enabled
    }
    component Pictures: ChatPictures {
        anchors.right: parent.right
        chat: root.chat
        room: root.room
        look: root.look
        onOpened: name => root.pictureOpened(name)
    }

    Column {
        id: column

        x: root.width - root.room
        width: root.room
        spacing: 5

        Flow {
            id: head

            readonly property real tall: KodosiTheme.scaled(root.agent.length > 0 || root.project.length > 0 ? 22 : 16)

            anchors.right: parent.right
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
                height: head.tall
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
        Pictures { pictures: root.relay ? [] : root.line.pictures || [] }
        Item {
            id: card

            readonly property real end: root.relay ? 15 : 12

            anchors.right: parent.right
            visible: said.height > 0
            width: said.x + said.width + end
            height: said.height + 16

            Raised {
                anchors.fill: parent
                radius: KodosiTheme.radiusLg
                look: root.look
                fill: root.look.raised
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
            Column {
                id: said

                readonly property real widest: root.room - x - card.end

                x: 12
                y: 8
                spacing: 4

                PlainLabel {
                    visible: root.count > 1
                    width: Math.min(implicitWidth, said.widest)
                    text: qsTr("%1 messages in %2").arg(root.count).arg(root.project)
                    color: root.look.ink
                    font.weight: Font.Medium
                    wraps: true
                }
                Footnote {
                    visible: root.count > 1 && root.person.length > 0
                    width: Math.min(implicitWidth, said.widest)
                    text: root.person
                    color: root.look.inkMuted
                    wraps: true
                }
                MentionText {
                    visible: root.count <= 1 && !handed.active && root.text.length > 0
                    width: Math.min(implicitWidth, said.widest)
                    text: Prose.styled(Mentions.html(root.parts, "", root.look), root.look)
                    parts: root.parts
                    look: root.look
                    Accessible.ignored: true
                    onLinkActivated: link => root.linkActivated(link)
                }
                Loader {
                    active: !!root.line.fromNote
                    visible: active
                    sourceComponent: ChatFromNote {
                        note: root.line.fromNote
                        open: root.noteOpen
                        look: root.look
                        widest: said.widest
                        onToggleRequested: root.noteToggled()
                    }
                }
                Loader {
                    id: handed

                    active: !!root.line.handoff
                    visible: active
                    sourceComponent: ChatHandOff {
                        handoff: root.line.handoff
                        look: root.look
                        widest: said.widest
                    }
                }
            }
            CopyKey {
                x: -width - 6
                y: card.height - height - 5
                size: 22
                enabled: root.text.length > 0
                message: root.text
                shown: root.pointed
                terminalLook: root.look
            }
        }
        Pictures { pictures: root.relay ? root.line.pictures || [] : [] }
        ChatFiles {
            anchors.right: parent.right
            files: root.line.files || []
            widest: root.room
            look: root.look
        }
    }
}
