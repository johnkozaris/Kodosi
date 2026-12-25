pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts
import Kodosi.Models 1.0 as Models

/// What the agent does now above the message box: its tasks, its helpers and the messages that wait.
Flickable {
    id: root

    required property Models.SessionChat chat
    required property var session
    required property Look look
    required property string agent
    required property real room
    property bool followsQueue: true
    property Item reading
    property real readingOffset: 0

    signal terminalRequested()
    signal linkActivated(string link)
    signal pictureOpened(string name)

    readonly property bool hasContent: chat.tasks.length > 0 || chat.helpers.length > 0 || chat.queued.length > 0

    visible: hasContent
    implicitHeight: Math.min(contentHeight, room)
    contentHeight: activity.implicitHeight
    contentWidth: width
    clip: true
    interactive: contentHeight > height
    boundsBehavior: Flickable.StopAtBounds
    ScrollBar.vertical: KScrollBar {
        id: bar

        prominent: root.interactive
        onPressedChanged: if (!pressed) root.rememberPosition()
    }

    function rememberPosition(): void {
        followsQueue = atYEnd
        reading = null
        if (!followsQueue) {
            for (let i = 0; i < queue.count; ++i) {
                const row = queue.itemAt(i)
                if (row && row.y <= contentY + activity.spacing && row.y + row.height > contentY) {
                    reading = row
                    readingOffset = contentY - row.y
                    break
                }
            }
        }
    }

    function followQueue(): void {
        if (moving || bar.pressed)
            return
        if (!interactive) {
            reading = null
            followsQueue = true
        } else if (followsQueue && chat.queued.length > 0) {
            contentY = originY + contentHeight - height
        } else if (reading) {
            contentY = Math.max(originY, Math.min(reading.y + readingOffset, originY + contentHeight - height))
        }
    }

    onChatChanged: {
        tasks.open = false
        helpers.open = false
        helpers.saying = []
        reading = null
        followsQueue = true
        contentY = originY
        Qt.callLater(followQueue)
    }
    onMovementEnded: rememberPosition()
    onContentHeightChanged: Qt.callLater(followQueue)
    onHeightChanged: Qt.callLater(followQueue)

    ColumnLayout {
        id: activity

        width: root.width
        spacing: 8

        ChatTasks {
            id: tasks
            list: root.chat.tasks
            look: root.look
        }
        ChatHelpers {
            id: helpers
            chat: root.chat
            session: root.session
            look: root.look
            onLinkActivated: link => root.linkActivated(link)
        }
        Repeater {
            id: queue

            model: Models.KeyedList { values: root.chat.queued }

            ChatQueuedMessage {
                chat: root.chat
                look: root.look
                agent: root.agent
                onTerminalRequested: root.terminalRequested()
                onPictureOpened: name => root.pictureOpened(name)
            }
        }
    }
}
