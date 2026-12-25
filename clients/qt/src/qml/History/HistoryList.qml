pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts
import Kodosi.Models 1.0 as Models

/// The saved conversations to choose from.
ListView {
    id: root

    readonly property var history: Models.ConversationHistory
    readonly property string selectedId: history.selectedConversation.nativeConversationId || ""

    clip: true
    spacing: 2
    model: history.conversations

    ScrollBar.vertical: KScrollBar {}
    delegate: KKey {
        id: conversation

        required property var modelData
        readonly property bool selected: root.selectedId === modelData.nativeConversationId

        Accessible.name: title.text
        Accessible.selected: selected
        width: root.width
        height: Math.max(48, labels.implicitHeight + 20)
        radius: KodosiTheme.radiusLg

        contentItem: Item {
            ColumnLayout {
                id: labels

                anchors.left: parent.left
                anchors.right: parent.right
                anchors.verticalCenter: parent.verticalCenter
                anchors.leftMargin: 12
                anchors.rightMargin: 12
                spacing: 4

                PlainLabel {
                    id: title

                    text: conversation.modelData.title || Models.Sessions.folderName(conversation.modelData.workingDirectory) || conversation.modelData.nativeConversationId
                    font.weight: Font.Medium
                    wraps: true
                    maximumLineCount: 2
                }
                RowLayout {
                    spacing: 5

                    KIcon { size: KodosiTheme.scaled(10); name: "folder"; color: KodosiTheme.inkFaint }
                    Caption {
                        Layout.fillWidth: true
                        Layout.maximumWidth: Math.ceil(implicitWidth)
                        text: Models.Sessions.folderName(conversation.modelData.workingDirectory)
                    }
                    Caption {
                        readonly property date date: new Date(conversation.modelData.updatedAt || NaN)

                        visible: !isNaN(date.getTime())
                        text: visible ? "· " + Prose.day(date) : ""
                    }
                }
            }
        }
        background: Item {
            Raised { anchors.fill: parent; radius: KodosiTheme.radiusLg; visible: conversation.selected }
            Rectangle {
                anchors.fill: parent
                radius: KodosiTheme.radiusLg
                color: KodosiTheme.alpha(KodosiTheme.ink, !conversation.selected && conversation.hovered ? 0.06 : 0)
            }
        }

        onClicked: Models.ConversationHistory.preview(modelData)
    }
    footer: Item {
        width: root.width
        height: more.visible ? 40 : 0

        KButton {
            id: more

            anchors.centerIn: parent
            compact: true
            variant: KButton.Ghost
            enabled: !root.history.busy
            text: qsTr("Show more")
            visible: root.history.hasMore

            onClicked: Models.ConversationHistory.loadMore()
        }
    }
}
