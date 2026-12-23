import Kodosi 1.0
import QtQuick
import QtQuick.Controls.Basic
import Kodosi.Models 1.0 as Models

/// What the conversation runs with, in one row that loses its words before it scrolls.
Flickable {
    id: root

    required property var facts
    required property var session
    required property string sessionId
    required property Look look
    required property Models.SessionChat chat
    readonly property int background: facts.background ?? 0
    readonly property real wordsWidth: (modelKey.visible ? modelKey.wordsWidth : 0) + (usageKey.visible ? usageKey.wordsWidth : 0)
    readonly property var room: [width, row.implicitWidth, wordsWidth]
    property bool named: true
    property alias model: modelKey
    property alias usage: usageKey
    property alias settings: settingsKey

    onRoomChanged: {
        if (width > 0)
            named = row.implicitWidth + (named ? 0 : wordsWidth + 1) <= width;
    }

    implicitHeight: 30
    contentWidth: row.implicitWidth
    contentHeight: height
    flickableDirection: Flickable.HorizontalFlick
    boundsBehavior: Flickable.StopAtBounds
    interactive: contentWidth > width + 0.5
    clip: interactive
    onInteractiveChanged: if (!interactive) returnToBounds()

    Row {
        id: row

        ChatModelKey {
            id: modelKey

            facts: root.facts
            session: root.session
            sessionId: root.sessionId
            look: root.look
            named: root.named
        }
        ChatUsageKey {
            id: usageKey

            facts: root.facts
            look: root.look
            named: root.named
        }
        ChatFactKey {
            id: settingsKey

            visible: root.chat.commands.some(command => command.opens === "settings")
            look: root.look
            Accessible.name: qsTr("Settings")
            tip: open ? "" : qsTr("Settings")
            marks: KIcon {
                anchors.verticalCenter: parent.verticalCenter
                size: KodosiTheme.scaled(13)
                name: "settings"
                color: settingsKey.ink
            }
            menu: KPopover {
                parent: settingsKey
                y: -height - 6
                width: 420
                padding: 12
                focus: true
                closePolicy: Popup.CloseOnEscape | Popup.CloseOnPressOutsideParent
                onAboutToShow: root.chat.askSettings()

                contentItem: ChatSettings {
                    chat: root.chat
                    look: root.look
                }
            }
        }
        ChatFactKey {
            visible: root.background > 0
            look: root.look
            tip: qsTr("%n commands run in the background", "", root.background)
            Accessible.name: tip
            marks: [
                KIcon {
                    anchors.verticalCenter: parent.verticalCenter
                    size: KodosiTheme.scaled(13)
                    name: "sync"
                    color: root.look.inkMuted
                },
                Footnote {
                    anchors.verticalCenter: parent.verticalCenter
                    text: String(root.background)
                    color: root.look.inkMuted
                }
            ]
        }
    }
}
