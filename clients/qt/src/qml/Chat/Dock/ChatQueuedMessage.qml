pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts
import Kodosi.Models 1.0 as Models

/// A message that waits until the agent takes it.
Item {
    id: root

    required property var modelData
    required property Models.SessionChat chat
    required property Look look
    required property string agent
    readonly property string refusal: modelData.refused || ""
    readonly property bool terminal: modelData.terminal === true
    readonly property string given: modelData.given || ""
    readonly property string words: modelData.text || ""
    readonly property var pictures: modelData.pictures || []
    readonly property var files: [modelData.fromNote?.name, ...(modelData.files || [])].filter(name => !!name)
    readonly property bool attached: pictures.length > 0 || files.length > 0
    readonly property real widest: Math.max(0, width - (given.length > 0 ? 40 : 68))
    readonly property real gap: words.length > 0 && attached ? 6 : 0
    readonly property real wordsWidth: handed.active ? handed.implicitWidth
        : (words.length > 0 ? wordsText.implicitWidth : 0) + gap + (attached ? tiles.width : 0)

    signal terminalRequested
    signal pictureOpened(name: string)

    Layout.fillWidth: true
    implicitHeight: content.implicitHeight

    KIconButton {
        visible: root.given.length === 0
        x: content.x + bubble.x - width - 6
        y: (bubble.height - height) / 2
        glyph: "close"
        size: 22
        terminalLook: root.look
        Accessible.name: qsTr("Remove")
        onClicked: root.chat.unqueue(root.modelData.id)
    }
    Column {
        id: content

        anchors.right: parent.right
        width: Math.min(root.widest, Math.max(root.wordsWidth + 40,
            showTerminal.visible ? showTerminal.implicitWidth : 0,
            refusalLabel.visible ? refusalLabel.implicitWidth : 0))
        spacing: 4

        Item {
            id: bubble

            readonly property real lineHeight: wordsText.contentHeight / Math.max(1, wordsText.lineCount)
            readonly property real wordsTop: 8 + (tiles.visible ? Math.max(0, (tiles.height - lineHeight) / 2) : 0)

            anchors.right: parent.right
            width: Math.min(root.wordsWidth + 40, parent.width)
            height: (handed.active ? handed.height : Math.max(wordsArea.visible ? wordsArea.y - 8 + wordsArea.height : 0,
                tiles.visible ? tiles.height : 0)) + 16
            ToolTip.visible: bubbleHover.hovered
            ToolTip.text: waitingSign.Accessible.name
            ToolTip.delay: Tip.delay

            Raised {
                anchors.fill: parent
                radius: 14
                look: root.look
                fill: root.look.lifted
            }

            HoverHandler { id: bubbleHover }

            KIcon {
                id: waitingSign

                x: 12
                y: bubble.wordsTop + 3
                size: 10
                name: root.terminal ? "terminal" : root.refusal.length > 0 ? "warning"
                    : "clock"
                color: !root.terminal && root.refusal.length > 0 ? root.look.caution : root.look.inkFaint
                Accessible.role: Accessible.StaticText
                Accessible.name: root.terminal ? qsTr("Command needs terminal view")
                    : root.refusal.length > 0 ? root.refusal
                    : root.given === "step" ? qsTr("%1 reads this before its next step.").arg(root.agent)
                    : root.given === "turn" ? qsTr("%1 reads this after its turn.").arg(root.agent)
                    : qsTr("Waiting for %1").arg(root.agent)
            }
            Item {
                id: wordsArea

                x: 28
                y: bubble.wordsTop
                visible: !handed.active && root.words.length > 0
                width: Math.max(0, bubble.width - 40 - root.gap - (tiles.visible ? tiles.width : 0))
                height: wordsText.lineCount > 2 ? Math.ceil(bubble.lineHeight * 2) : wordsText.contentHeight
                clip: true

                KReadOnlyText {
                    id: wordsText

                    width: parent.width
                    text: root.words
                    font.pixelSize: KodosiTheme.fontFootnote
                    look: root.look
                }
            }
            Loader {
                id: handed

                x: 28
                y: 8
                active: !!root.modelData.handoff
                sourceComponent: ChatHandOff {
                    handoff: root.modelData.handoff
                    look: root.look
                    widest: root.widest - 40
                    pixelSize: KodosiTheme.fontFootnote
                    markSize: 15
                }
            }
            Flow {
                id: tiles

                readonly property real room: (root.widest - 40) / (root.words.length > 0 ? 2 : 1)

                x: wordsArea.visible ? wordsArea.x + wordsArea.width + root.gap : 28
                y: 8 + Math.max(0, (bubble.lineHeight - height) / 2)
                visible: !handed.active && root.attached
                width: Math.min(room, pictureTiles.width + fileTiles.width
                    + (pictureTiles.visible && fileTiles.visible ? spacing : 0))
                spacing: 4

                ChatPictures {
                    id: pictureTiles

                    chat: root.chat
                    pictures: root.pictures
                    kind: "queue"
                    room: tiles.room
                    look: root.look
                    onOpened: name => root.pictureOpened(name)
                }
                ChatFiles {
                    id: fileTiles

                    files: root.files
                    size: 24
                    widest: tiles.room
                    look: root.look
                }
            }
        }
        Caption {
            id: refusalLabel

            anchors.right: parent.right
            width: parent.width
            visible: !root.terminal && text.length > 0
            text: root.refusal
            color: root.look.caution
            horizontalAlignment: Text.AlignRight
            wraps: true
            maximumLineCount: 3
        }
        KKey {
            id: showTerminal

            anchors.right: parent.right
            visible: root.terminal
            implicitWidth: showRow.implicitWidth + 16
            implicitHeight: KodosiTheme.scaled(20)
            radius: height / 2
            focusInk: root.look.accentStrong
            Accessible.name: showWords.text
            onClicked: root.terminalRequested()

            fill: root.look.accentSoft
            contentItem: Item {
                Row {
                    id: showRow

                    anchors.centerIn: parent
                    spacing: 4

                    KIcon {
                        anchors.verticalCenter: parent.verticalCenter
                        size: KodosiTheme.scaled(10)
                        name: "terminal"
                        color: showWords.color
                    }
                    Caption {
                        id: showWords

                        anchors.verticalCenter: parent.verticalCenter
                        text: qsTr("Command needs terminal view")
                        color: showTerminal.hovered ? root.look.accent : root.look.accentStrong
                        font.weight: Font.Medium
                    }
                }
            }
        }
    }
}
