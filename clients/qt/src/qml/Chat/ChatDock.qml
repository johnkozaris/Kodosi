pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts
import Kodosi.Models 1.0 as Models

Item {
    id: root

    required property Models.SessionChat chat
    required property var session
    required property string sessionId
    required property Look look
    required property string agent
    property real room: 600
    readonly property real dockLimit: Math.max(0, room - 72)
    readonly property real aboveComposer: Math.max(0, dockLimit - 12 - composerArea.implicitHeight - dock.spacing)
    readonly property real askRoom: aboveComposer - (activity.visible ? activity.implicitHeight + dock.spacing : 0)
    readonly property bool typed: /\S/.test(chat.draft)
    readonly property bool inTerminal: chat.ask.kind === "terminal"
    readonly property bool sendable: !inTerminal && (typed || (!chat.attachments.empty && !chat.asking))
    readonly property bool waits: chat.sending || (!chat.asking && chat.attachments.preparing > 0)
    readonly property bool stops: chat.working && !sendable
    readonly property bool away: chat.loaded && chat.state === "away"
    readonly property real column: Math.min(760, width - 20)
    readonly property var suggestions: {
        const draft = chat.draft
        if (chat.asking || chat.literalDraft || draft.length === 0 || draft[0] !== "/" || draft.length > 64 || /\s/.test(draft))
            return []
        const letters = draft.slice(1).toLowerCase()
        const starting = chat.commands.filter(command => command.name.toLowerCase().startsWith(letters))
        if (letters.length === 0)
            return starting
        const rest = chat.commands.filter(command => !command.name.toLowerCase().startsWith(letters))
        return starting.filter(command => command.name.toLowerCase() === letters).concat(
            starting.filter(command => command.name.toLowerCase() !== letters),
            rest.filter(command => command.name.toLowerCase().includes(letters)),
            rest.filter(command => !command.name.toLowerCase().includes(letters)
                && command.description.toLowerCase().includes(letters)))
    }
    readonly property bool offersCommands: suggestions.length > 0 && !away && chat.canWrite
    readonly property bool offersNames: names.list.length > 0 && !away && chat.canWrite
    property string pickedName: ""
    readonly property int picked: Math.max(0, suggestions.findIndex(command => command.name === pickedName))

    signal sent()
    signal terminalRequested()
    signal linkActivated(string link)
    signal pictureOpened(string name)

    NamePicker {
        id: names

        editor: field
        targets: Mentions.peerTargets(root.chat.peers)
        offers: (field.activeFocus || peerMenu.visible) && root.suggestions.length === 0
    }

    function focusComposer(): void {
        field.forceActiveFocus()
    }
    function send(): void {
        if (!root.sendable || root.waits || !root.chat.canWrite)
            return
        const control = root.chat.control(root.chat.draft)
        if (control.length > 0 && root.open(control)) {
            root.chat.draft = ""
        } else if (root.chat.submit()) {
            root.sent()
        }
    }
    function mention(target: var): void {
        names.pick(target)
    }
    function handOff(target: var): void {
        const query = Mentions.queryAt(field)
        if (!query || !root.chat.handOff(target.id))
            return
        const at = field.cursorPosition - query.length
        root.chat.draft = field.text.slice(0, at) + field.text.slice(field.cursorPosition)
        field.cursorPosition = at
        root.sent()
    }
    function open(control: string): bool {
        if (chat.asking || !chat.attachments.empty)
            return false
        if (control === "model")
            return factsRow.openModel()
        if (control === "usage")
            return factsRow.openUsage()
        if (control === "settings")
            return factsRow.openSettings()
        return false
    }
    function move(step: int): bool {
        const count = root.suggestions.length
        if (count === 0)
            return names.move(step)
        root.pickedName = root.suggestions[(root.picked + step + count) % count].name
        return true
    }
    function complete(): bool {
        if (root.suggestions.length === 0)
            return names.complete()
        const command = root.suggestions[root.picked]
        if (root.chat.draft === "/" + command.name)
            return false
        root.choose(command)
        return true
    }
    function choose(command: var): void {
        if (!root.offersCommands)
            return
        root.pickedName = ""
        if ((command.opens || "").length > 0 && root.open(command.opens)) {
            root.chat.draft = ""
        } else {
            root.chat.draft = "/" + command.name + " "
            field.forceActiveFocus()
        }
    }

    implicitHeight: Math.min(room, Math.max(dockLimit, dock.Layout.minimumHeight + 12), dock.implicitHeight + 12)
    objectName: "chat.dock"

    ColumnLayout {
        id: dock

        x: (root.width - root.column) / 2
        y: 4
        width: root.column
        height: Math.min(implicitHeight, Math.max(0, root.height - 12))
        spacing: 8

        Flickable {
            id: panels

            Layout.fillWidth: true
            Layout.fillHeight: true
            Layout.minimumHeight: Math.min(implicitHeight, 56)
            visible: activity.hasContent || questions.count > 0 || root.chat.waitingForAgent || notices.count > 0 || root.away
                || root.offersCommands || root.offersNames
            implicitHeight: stack.implicitHeight
            contentHeight: stack.height
            contentWidth: width
            interactive: contentHeight > height
            clip: interactive
            boundsBehavior: Flickable.StopAtBounds
            ScrollBar.vertical: KScrollBar {}

            function showBottom(): void {
                contentY = Math.max(0, contentHeight - height)
            }

            onHeightChanged: Qt.callLater(showBottom)
            onContentHeightChanged: Qt.callLater(showBottom)

            ColumnLayout {
                id: stack

                width: panels.width
                height: Math.max(panels.height, Layout.minimumHeight)
                spacing: dock.spacing

                ChatActivity {
                    id: activity

                    Layout.fillWidth: true
                    Layout.fillHeight: true
                    Layout.minimumHeight: Math.min(implicitHeight, 28)
                    chat: root.chat
                    session: root.session
                    look: root.look
                    agent: root.agent
                    room: Math.max(48, Math.min(KodosiTheme.scaled(220), root.aboveComposer * (root.chat.asking ? 0.22 : 0.4)))
                    onTerminalRequested: root.terminalRequested()
                    onLinkActivated: link => root.linkActivated(link)
                    onPictureOpened: name => root.pictureOpened(name)
                }
                Repeater {
                    id: questions
                    model: root.chat.ask.id ? [root.chat.ask] : []
                    ChatAskCard {
                        required property var modelData
                        Layout.fillWidth: true
                        Layout.fillHeight: true
                        Layout.minimumHeight: 76
                        enabled: root.chat.canWrite
                        ask: modelData
                        chat: root.chat
                        session: root.session
                        look: root.look
                        room: root.askRoom
                        onTerminalRequested: root.terminalRequested()
                        onLinkActivated: link => root.linkActivated(link)
                    }
                }
                PlainLabel {
                    visible: root.chat.waitingForAgent
                    Layout.fillWidth: true
                    text: qsTr("Waiting for %1").arg(root.agent)
                    color: root.look.inkMuted
                    font.pixelSize: KodosiTheme.fontFootnote
                    elide: Text.ElideRight
                }
                Repeater {
                    id: notices
                    readonly property string warning: !root.chat.unconfirmed ? ""
                        : root.chat.canWrite ? qsTr("Your answer was not confirmed. Check before sending again.")
                        : qsTranslate("ReconnectingNotice", "Reconnecting")
                    model: [root.chat.failure || warning, root.chat.asking ? "" : root.chat.refusal].filter(words => words.length > 0)

                    RowLayout {
                        id: failure

                        required property string modelData

                        Layout.fillWidth: true
                        Layout.leftMargin: 6
                        spacing: 7

                        Rectangle {
                            implicitWidth: 6
                            implicitHeight: 6
                            radius: 3
                            color: root.look.caution
                        }
                        PlainLabel {
                            Layout.fillWidth: true
                            text: failure.modelData
                            color: root.look.inkMuted
                            font.pixelSize: KodosiTheme.fontFootnote
                            wrapMode: Text.WordWrap
                            maximumLineCount: 3
                            elide: Text.ElideRight
                        }
                    }
                }
                PlainLabel {
                    Layout.fillWidth: true
                    Layout.topMargin: 10
                    Layout.bottomMargin: 10
                    visible: root.away
                    text: qsTr("No agent runs in this session")
                    color: root.look.inkFaint
                    font.pixelSize: KodosiTheme.fontFootnote
                    horizontalAlignment: Text.AlignHCenter
                    objectName: "chat.away"
                }
                Item {
                    id: commandList

                    readonly property real rowHeight: KodosiTheme.scaled(44)

                    Layout.fillWidth: true
                    Layout.fillHeight: true
                    Layout.minimumHeight: Math.min(implicitHeight, rowHeight + 8)
                    implicitHeight: Math.min(commandView.contentHeight, rowHeight * 6.5) + 8
                    visible: root.offersCommands
                    objectName: "chat.commands"
                    Accessible.role: Accessible.List
                    Accessible.name: qsTr("Commands")

                    Raised {
                        anchors.fill: parent
                        radius: KodosiTheme.radiusLg
                        look: root.look
                        fill: root.look.raised
                    }
                    SuggestionList {
                        id: commandView

                        anchors.fill: parent
                        anchors.margins: 4
                        model: root.suggestions
                        highlighted: root.picked

                        delegate: KKey {
                            id: commandRow

                            required property var modelData
                            required property int index

                            width: ListView.view.width
                            implicitHeight: commandList.rowHeight
                            focusPolicy: Qt.NoFocus
                            objectName: "chat.command." + modelData.name
                            Accessible.name: "/" + modelData.name
                            Accessible.description: [modelData.hint, modelData.origin, modelData.description,
                                modelData.terminal ? qsTr("Command needs terminal view") : ""].filter(Boolean).join(" · ")
                            onHoveredChanged: {
                                if (hovered)
                                    root.pickedName = modelData.name
                            }
                            onClicked: root.choose(modelData)

                            background: SelectionPill {
                                visible: commandRow.ListView.isCurrentItem
                                look: root.look
                            }
                            contentItem: Item {
                                PlainLabel {
                                    x: 10
                                    anchors.bottom: parent.bottom
                                    anchors.bottomMargin: 2
                                    width: parent.width - 20
                                    text: [commandRow.modelData.origin, commandRow.modelData.description].filter(Boolean).join("  ")
                                    color: root.look.inkMuted
                                    font.pixelSize: KodosiTheme.fontCaption
                                    elide: Text.ElideRight
                                }
                                Row {
                                    x: 10
                                    width: parent.width - 20
                                    anchors.top: parent.top
                                    anchors.topMargin: 2
                                    spacing: 10

                                    PlainLabel {
                                        id: commandName

                                        width: Math.min(implicitWidth, parent.width * (commandRow.modelData.terminal ? 0.6 : 1))
                                        text: "/" + commandRow.modelData.name + (commandRow.modelData.hint ? " " + commandRow.modelData.hint : "")
                                        color: root.look.ink
                                        font.family: "monospace"
                                        font.pixelSize: KodosiTheme.fontFootnote
                                        elide: Text.ElideRight
                                    }
                                    Rectangle {
                                        anchors.verticalCenter: commandName.verticalCenter
                                        visible: commandRow.modelData.terminal === true
                                        width: Math.min(viewRow.implicitWidth + 16, Math.max(0, parent.width - commandName.width - 10))
                                        height: KodosiTheme.scaled(20)
                                        radius: height / 2
                                        color: root.look.accentSoft
                                        clip: true

                                        Row {
                                            id: viewRow

                                            anchors.centerIn: parent
                                            spacing: 4

                                            KIcon {
                                                anchors.verticalCenter: parent.verticalCenter
                                                size: KodosiTheme.scaled(10)
                                                name: "terminal"
                                                color: root.look.accentStrong
                                            }
                                            PlainLabel {
                                                anchors.verticalCenter: parent.verticalCenter
                                                text: qsTr("Command needs terminal view")
                                                color: root.look.accentStrong
                                                font.pixelSize: KodosiTheme.fontCaption
                                                font.weight: Font.Medium
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                MentionList {
                    Layout.fillWidth: true
                    Layout.fillHeight: true
                    Layout.minimumHeight: 42
                    visible: root.offersNames
                    suggestions: names.list
                    highlighted: names.highlighted
                    look: root.look
                    identifier: "chat.mention"
                    onPicked: target => root.mention(target)
                    onMenuRequested: (target, row, position) => {
                        peerMenu.target = target
                        peerMenu.popupFor(row, position)
                    }
                }
            }
        }
        Item {
            id: composerArea

            readonly property real filesHeight: tray.visible ? tray.height + 4 : 0
            readonly property real keysHeight: 30
            readonly property real minimumText: Math.min(field.implicitHeight, 40)

            Layout.fillWidth: true
            Layout.fillHeight: true
            Layout.minimumHeight: minimumText + keysHeight + 10 + (tray.visible ? 36 : 0)
            visible: !root.away
            implicitHeight: Math.min(176, field.implicitHeight) + keysHeight + 10 + (tray.visible ? tray.implicitHeight + 4 : 0)

            Behavior on implicitHeight { NumberAnimation { id: composerResize; duration: KodosiTheme.motionSnappy; easing.type: Easing.OutCubic } }

            ComposerBox {
                anchors.fill: parent
                look: root.look
                focused: field.activeFocus
            }
            TapHandler {
                onTapped: field.forceActiveFocus()
            }
            DraftTray {
                id: tray

                x: 11
                y: 7
                width: parent.width - 22
                height: Math.max(0, Math.min(implicitHeight, parent.height - composerArea.keysHeight - composerArea.minimumText - 14))
                visible: !root.chat.asking && !root.chat.attachments.empty
                attachments: root.chat.attachments
                identifier: "chat.draft"
                look: root.look
            }
            KScrollView {
                anchors.fill: parent
                anchors.margins: 5
                anchors.topMargin: 5 + composerArea.filesHeight
                anchors.bottomMargin: 5 + composerArea.keysHeight
                contentWidth: availableWidth
                ScrollBar.vertical.policy: composerResize.running ? ScrollBar.AlwaysOff : ScrollBar.AsNeeded

                ComposerInput {
                    id: field

                    draft: root.chat.draft
                    placeholderText: root.inTerminal ? "" : root.chat.asking ? qsTr("Or say what to do instead") : qsTr("Message %1").arg(root.agent)
                    placeholderTextColor: root.look.inkFaint
                    color: root.look.ink
                    selectionColor: root.look.accent
                    selectedTextColor: root.look.accentInk
                    font.family: KodosiTheme.fontFamily
                    font.pixelSize: KodosiTheme.fontBody
                    topPadding: 7
                    bottomPadding: 4
                    leftPadding: 10
                    enabled: root.chat.canWrite && !root.inTerminal
                    objectName: "chat.input"
                    Accessible.name: placeholderText
                    onActiveFocusChanged: {
                        if (!activeFocus || root.chat.asking)
                            return
                        const chat = root.chat
                        const draft = chat.attachments.version
                        Models.SessionActions.giveTypedKeys(root.sessionId, field, () =>
                            field.Window.active && field.enabled && field.visible && chat === root.chat
                            && chat.sessionId === root.sessionId && chat.canWrite && !chat.asking && chat.attachments.version === draft)
                    }
                    onEdited: words => root.chat.draft = words
                    Keys.onPressed: event => {
                        if (!root.chat.asking && event.matches(StandardKey.Paste))
                            event.accepted = root.chat.attachments.paste()
                    }
                    onSubmitted: {
                        if (!root.complete())
                            root.send()
                    }
                    Keys.onUpPressed: event => {
                        event.accepted = root.move(-1)
                    }
                    Keys.onDownPressed: event => {
                        event.accepted = root.move(1)
                    }
                    Keys.onEscapePressed: event => event.accepted = names.dismiss()
                    Keys.onTabPressed: {
                        if (!root.complete())
                            nextItemInFocusChain(true).forceActiveFocus(Qt.TabFocusReason)
                    }
                    Keys.onBacktabPressed: nextItemInFocusChain(false).forceActiveFocus(Qt.BacktabFocusReason)

                    Connections {
                        function onDraftChanged() {
                            root.pickedName = ""
                        }

                        target: root.chat
                    }
                }
            }
            ChatFacts {
                id: factsRow

                anchors.left: parent.left
                anchors.right: sendSlot.left
                anchors.bottom: parent.bottom
                anchors.leftMargin: 5
                anchors.rightMargin: 6
                anchors.bottomMargin: 5
                height: composerArea.keysHeight
                facts: root.chat.facts
                chat: root.chat
                session: root.session
                sessionId: root.sessionId
                look: root.look
            }
            ComposerActions {
                id: sendSlot

                anchors.right: parent.right
                anchors.bottom: parent.bottom
                anchors.margins: 5
                identifier: "chat"
                look: root.look
                enabled: root.chat.canWrite
                stops: root.stops
                ready: root.sendable && !root.waits && root.chat.canWrite
                onStop: root.chat.stop()
                onSend: root.send()
            }
        }
    }
    ChatPeerMenu {
        id: peerMenu

        identifier: "chat.mention.menu"
        onMentionChosen: target => root.mention(target)
        onHandOffChosen: target => root.handOff(target)
    }
}
