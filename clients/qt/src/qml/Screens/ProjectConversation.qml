pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts
import Kodosi 1.0
import Kodosi.Models 1.0 as Models

Item {
    id: root

    readonly property string projectId: Models.Projects.selectedProjectId
    readonly property var presentation: Models.Projects.presentation
    readonly property var content: Models.Projects.content
    readonly property var messages: Models.Projects.messages
    readonly property var confirmed: content.messages || []
    readonly property var returned: presentation.returnedPost
    readonly property var sessionsById: {
        const map = {};
        for (const session of Models.Sessions.sessions)
            map[session.id] = session;
        return map;
    }
    readonly property var targets: Mentions.targets(Models.Projects.members, Models.Projects.sessionIds)
    readonly property bool canSend: !Models.Projects.busy && !returned && field.text.trim().length > 0
    property bool copied: false

    signal terminalRequested(string sessionId)
    signal blockAsked(string handle, string name)
    signal reportAsked(string handle, string name)

    function send(): void {
        Models.Projects.act({ type: "post", text: field.text.trim() });
        transcript.toEnd();
    }

    NamePicker {
        id: names

        editor: field
        targets: root.targets
        selfId: Models.Account.userId
    }

    onProjectIdChanged: transcript.open(Models.Projects.presentation.reading)

    ColumnLayout {
        anchors.fill: parent
        spacing: 0

        RowLayout {
            Layout.fillWidth: true
            Layout.preferredHeight: 46
            Layout.leftMargin: 16
            Layout.rightMargin: 10

            PlainLabel { text: qsTr("Chat"); font.weight: Font.DemiBold; Layout.fillWidth: true }
            KButton {
                compact: true
                variant: KButton.Ghost
                iconName: root.copied ? "check" : "agent"
                text: root.copied ? qsTr("Copied") : qsTr("Bring an agent")
                Accessible.name: qsTr("Copy agent instructions")
                tip: qsTr("Copy the instructions. Paste them into your agent.")
                onClicked: { Models.Projects.copyAgentInstructions(); root.copied = true; copiedTimer.restart(); }
            }
            KIconButton {
                id: chatOptionsButton
                glyph: "more"
                size: 26
                open: chatOptions.visible
                Accessible.name: qsTr("Chat options")
                onClicked: chatOptions.visible ? chatOptions.close() : chatOptions.open()

                KMenu {
                    id: chatOptions
                    x: chatOptionsButton.width - width
                    y: chatOptionsButton.height + 4
                    closePolicy: Popup.CloseOnEscape | Popup.CloseOnPressOutsideParent
                    transformOrigin: Popup.TopRight
                    KMenuItem {
                        text: qsTr("Clear chat…")
                        iconName: "erase"
                        destructive: true
                        enabled: root.confirmed.length > 0
                        onTriggered: clearChat.open()
                    }
                }
            }
        }
        Timer { id: copiedTimer; interval: 2000; onTriggered: root.copied = false }
        Item {
            Layout.fillWidth: true
            Layout.fillHeight: true

            ProjectSkeleton { anchors.fill: parent; visible: !root.content.projectId && !root.presentation.failure && root.messages.length === 0 }
            EmptyState {
                anchors.centerIn: parent
                width: parent.width - 48
                visible: !root.content.projectId && !!root.presentation.failure && root.messages.length === 0
                title: qsTr("The chat did not load")
                KButton { text: qsTr("Try again"); variant: KButton.Primary; onClicked: Models.Projects.act({ type: "read" }) }
            }
            ColumnLayout {
                anchors.centerIn: parent
                width: parent.width - 44
                visible: !!root.content.projectId && root.messages.length === 0
                spacing: 16

                PlainLabel {
                    text: qsTr("This is %1").arg(Models.Projects.selectedProject.name || "")
                    font.pixelSize: KodosiTheme.fontHeadline
                    font.weight: Font.DemiBold
                    wraps: true
                }
                Repeater {
                    model: [
                        { icon: "terminal", tint: KodosiTheme.tileGraphite, text: qsTr("Add a session. Everyone here can use it.") },
                        { icon: "agent", tint: KodosiTheme.tileOrange, text: qsTr("Bring an agent. It reads and writes here.") },
                        { icon: "at", tint: KodosiTheme.tileTeal, text: qsTr("Type @ to mention a person or a session.") }
                    ]
                    delegate: RowLayout {
                        id: step
                        required property var modelData
                        Layout.fillWidth: true
                        spacing: 11
                        IconTile { iconName: step.modelData.icon; tint: step.modelData.tint; size: 26 }
                        PlainLabel { text: step.modelData.text; color: KodosiTheme.inkMuted; wraps: true }
                    }
                }
            }
            ChatList {
                id: transcript
                anchors.fill: parent
                anchors.leftMargin: 12
                anchors.rightMargin: 4
                thread: Models.KeyedList { values: root.messages }
                paused: !root.visible
                spacing: 4
                rightMargin: 10
                reuseItems: true
                onReadingChanged: Models.Projects.setPresentation("reading", reading)
                header: Item {
                    readonly property bool trimmed: !root.content.hasOlder && !!root.content.historyTrimmed && root.confirmed.length > 0
                    width: transcript.width - transcript.rightMargin
                    height: root.content.hasOlder || trimmed ? 40 : 8
                    KButton {
                        anchors.centerIn: parent
                        visible: !!root.content.hasOlder && root.confirmed.length > 0
                        compact: true
                        variant: KButton.Ghost
                        iconName: "arrow-up"
                        text: qsTr("Earlier")
                        Accessible.name: qsTr("Earlier messages")
                        onClicked: {
                            transcript.hold();
                            Models.Projects.act({ type: "read", before: root.confirmed[0].position });
                        }
                    }
                    Caption {
                        anchors.centerIn: parent
                        width: parent.width - 24
                        visible: parent.trimmed
                        horizontalAlignment: Text.AlignHCenter
                        wraps: true
                        text: qsTr("Kodosi removed the oldest messages to make space for new ones.")
                    }
                }
                footer: Item { width: 1; height: 8 }
                delegate: ProjectMessageRow {
                    previous: index > 0 ? root.messages[index - 1] : null
                    targets: root.targets
                    terminal: modelData.terminalId ? root.sessionsById[modelData.terminalId] || null : null
                    onTerminalRequested: id => root.terminalRequested(id)
                    onLinkActivated: link => linkReview.follow(link, "")
                    onDeleteAsked: deleteMessage.ask(modelData.id)
                    onBlockAsked: (handle, name) => root.blockAsked(handle, name)
                    onReportAsked: (handle, name) => root.reportAsked(handle, name)
                }
            }
            LatestKey {
                readonly property int unread: root.presentation.unread || 0

                shown: !transcript.following && !transcript.atYEnd
                variant: unread > 0 ? KButton.Primary : KButton.Secondary
                text: unread > 0 ? qsTr("%n new", "", unread) : qsTr("Latest")
                onClicked: transcript.toEnd()
            }
        }
        ColumnLayout {
            visible: !!root.returned
            Layout.fillWidth: true
            Layout.leftMargin: 12
            Layout.rightMargin: 12
            spacing: 4
            PlainLabel {
                text: root.returned?.text || ""
                wraps: true
                maximumLineCount: 2
            }
            RowLayout {
                KIcon { name: "warning"; color: KodosiTheme.caution }
                Footnote {
                    text: root.returned?.reason || ""
                    wraps: true
                    maximumLineCount: 3
                }
                KButton {
                    text: qsTr("Add to draft")
                    variant: KButton.Tinted
                    compact: true
                    onClicked: {
                        Models.Projects.resolvePost(true);
                        field.forceActiveFocus();
                        field.cursorPosition = field.text.length;
                    }
                }
                KIconButton {
                    Accessible.name: qsTranslate("ChatDock", "Remove")
                    glyph: "close"
                    size: 24
                    onClicked: Models.Projects.resolvePost(false)
                }
            }
        }
        MentionList {
            Layout.fillWidth: true
            Layout.leftMargin: 10
            Layout.rightMargin: 10
            Layout.bottomMargin: 6
            visible: names.list.length > 0
            suggestions: names.list
            highlighted: names.highlighted
            onPicked: target => names.pick(target)
        }
        Item {
            Layout.fillWidth: true
            Layout.leftMargin: 10
            Layout.rightMargin: 10
            Layout.bottomMargin: 10
            Layout.topMargin: 4
            implicitHeight: Math.min(150, Math.max(40, field.implicitHeight + 10))

            ComposerBox { anchors.fill: parent; focused: field.activeFocus }
            RowLayout {
                anchors.fill: parent
                anchors.margins: 5
                spacing: 4

                KIconButton {
                    Layout.alignment: Qt.AlignBottom
                    size: 30
                    glyph: "at"
                    Accessible.name: qsTr("Mention someone or a session")
                    onClicked: names.begin()
                }
                KScrollView {
                    Layout.fillWidth: true
                    Layout.fillHeight: true
                    contentWidth: availableWidth

                    ComposerInput {
                        id: field
                        draft: root.presentation.message || ""
                        onEdited: words => Models.Projects.setPresentation("message", words)
                        placeholderText: qsTr("Message the project")
                        color: KodosiTheme.ink
                        placeholderTextColor: KodosiTheme.inkFaint
                        selectionColor: KodosiTheme.accent
                        selectedTextColor: KodosiTheme.accentInk
                        selectByMouse: true
                        font.family: KodosiTheme.fontFamily
                        font.pixelSize: KodosiTheme.fontCallout
                        topPadding: 6
                        bottomPadding: 6
                        leftPadding: 2
                        Accessible.name: qsTr("Message the project")
                        onSubmitted: {
                            if (!names.complete() && root.canSend)
                                root.send();
                        }
                        Keys.onTabPressed: event => event.accepted = names.complete()
                        Keys.onUpPressed: event => event.accepted = names.move(-1)
                        Keys.onDownPressed: event => event.accepted = names.move(1)
                        Keys.onEscapePressed: event => event.accepted = names.dismiss()
                    }
                }
                ComposerActions {
                    Layout.alignment: Qt.AlignBottom
                    ready: root.canSend
                    busy: Models.Projects.busy
                    sendLabel: qsTr("Send message")
                    onSend: root.send()
                }
            }
        }
    }
    KDialog {
        id: deleteMessage

        property string messageId: ""

        function ask(id: string): void {
            messageId = id;
            open();
        }

        destructive: true
        title: qsTr("Delete this message?")
        standardButtons: Dialog.Ok | Dialog.Cancel
        onOpened: standardButton(Dialog.Ok).text = qsTr("Delete message")
        onAccepted: Models.Projects.act({ type: "deleteMessage", messageId: deleteMessage.messageId })

        PlainLabel {
            width: 340
            color: KodosiTheme.inkMuted
            wraps: true
            text: qsTr("Everyone in the project sees that a message was deleted.")
        }
    }
    KDialog {
        id: clearChat
        destructive: true
        title: qsTr("Clear the chat for you?")
        standardButtons: Dialog.Ok | Dialog.Cancel
        onOpened: standardButton(Dialog.Ok).text = qsTr("Clear chat")
        onAccepted: Models.Projects.act({ type: "clearConversation" })

        PlainLabel {
            width: 340
            color: KodosiTheme.inkMuted
            wraps: true
            text: qsTr("The messages up to now disappear from all your devices. Everyone else keeps them.")
        }
    }
    LinkDialog {
        id: linkReview

        onCopyRequested: target => Models.DesktopFiles.copyText(target)
    }
}
