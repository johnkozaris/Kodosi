pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts
import Kodosi.Models 1.0 as Models

Item {
    id: root

    readonly property bool typed: /\S/.test(Models.Dosi.draft) || Models.Dosi.attachmentNames.length > 0
    readonly property bool stops: Models.Dosi.busy && !typed
    readonly property bool focused: field.activeFocus
    readonly property string fragment: focused && !Models.Dosi.asking ? Mentions.queryAt(field) : ""
    readonly property var mentions: {
        if (!fragment || fragment === dismissed)
            return []
        const agents = Models.Sessions.listedSessions.filter(session => !session.dosi && !session.stopped
            && session.status === "running" && session.connectionState !== "blocked"
            && Models.DesktopSettings.agentOf(session.program || "") !== "shell")
        return Mentions.suggestions(fragment, agents.map(session => ({ id: session.id, name: session.name,
            detail: session.hostLabel, program: session.program, kind: "terminal" })), "")
    }
    property int highlighted: 0
    property string dismissed: ""

    onFragmentChanged: {
        highlighted = 0
        dismissed = ""
    }
    function move(step: int): bool {
        if (!mentions.length)
            return false
        highlighted = (Math.min(highlighted, mentions.length - 1) + step + mentions.length) % mentions.length
        return true
    }
    function complete(): bool {
        if (!mentions.length)
            return false
        Mentions.insertAt(field, mentions[Math.min(highlighted, mentions.length - 1)])
        dismissed = root.fragment
        return true
    }

    function focusField(): void {
        field.forceActiveFocus()
    }
    function toEnd(): void {
        field.cursorPosition = field.length
    }

    implicitHeight: column.implicitHeight + 16
    objectName: "dosi.composer"
    DropArea {
        anchors.fill: parent
        keys: ["text/uri-list"]
        onDropped: drop => {
            if (drop.hasUrls && !Models.Dosi.filesHeld) {
                Models.Dosi.addFiles(drop.urls, Models.Dosi.draftVersion);
                drop.accept(Qt.CopyAction);
            }
        }
    }

    Connections {
        function onDraftChanged() {
            if (field.text !== Models.Dosi.draft)
                field.text = Models.Dosi.draft
        }
        function onAsked() {
            field.forceActiveFocus()
            field.cursorPosition = field.length
        }

        target: Models.Dosi
    }

    Column {
        id: column
        x: 10
        y: 6
        width: parent.width - 20
        spacing: 6

        add: Transition {
            NumberAnimation { property: "opacity"; from: 0; to: 1; duration: KodosiTheme.motionFade }
            NumberAnimation { property: "scale"; from: 0.97; to: 1; duration: KodosiTheme.motionSpring; easing.type: Easing.OutBack; easing.overshoot: KodosiTheme.overshoot }
        }
        move: Transition {
            NumberAnimation { property: "y"; duration: KodosiTheme.motionSpring; easing.type: Easing.OutCubic }
        }

        Bezel {
            id: tray

            readonly property real rowHeight: Math.max(26, KodosiTheme.scaled(26))
            readonly property bool grouped: queue.count > 1

            width: parent.width
            height: queueKey.height + queue.height
            visible: queue.count > 0
            quiet: true
            fill: KodosiTheme.raised

            KIcon {
                x: 10
                y: (tray.rowHeight - height) / 2
                width: 10
                height: 10
                name: "clock"
                color: KodosiTheme.inkFaint
            }
            AbstractButton {
                id: queueKey

                width: parent.width
                height: tray.grouped ? tray.rowHeight : 0
                visible: tray.grouped
                leftPadding: 27
                rightPadding: 10
                checkable: true
                activeFocusOnTab: true
                hoverEnabled: true
                objectName: "dosi.queue"
                Accessible.id: objectName
                text: qsTr("%n messages queued", "", queue.count)
                Accessible.name: text
                Accessible.description: checked ? qsTranslate("Sidebar", "Expanded") : qsTranslate("Sidebar", "Collapsed")
                onVisibleChanged: if (!visible) checked = false

                contentItem: RowLayout {
                    spacing: 7
                    PlainLabel {
                        Layout.fillWidth: true
                        text: queueKey.text
                        color: queueKey.hovered ? KodosiTheme.ink : KodosiTheme.inkMuted
                        font.pixelSize: KodosiTheme.fontFootnote
                        elide: Text.ElideRight
                    }
                    KIcon {
                        Layout.preferredWidth: 10
                        Layout.preferredHeight: 10
                        name: "disclosure"
                        rotation: queueKey.checked ? 90 : 0
                        color: KodosiTheme.inkFaint

                        Behavior on rotation { NumberAnimation { duration: KodosiTheme.motionSnappy; easing.type: Easing.OutCubic } }
                    }
                }
                KFocusIndicator { active: queueKey.visualFocus }
            }
            ListView {
                id: queue

                y: queueKey.height
                width: parent.width
                height: tray.grouped && !queueKey.checked ? 0 : Math.min(count, 3) * tray.rowHeight
                visible: height > 0
                clip: true
                interactive: contentHeight > height
                layer.enabled: interactive && GraphicsInfo.api === GraphicsInfo.Software
                boundsBehavior: Flickable.StopAtBounds
                ScrollBar.vertical: KScrollBar { prominent: queue.interactive }
                model: Models.KeyedList { values: Models.Dosi.details.queued || [] }
                onVisibleChanged: if (visible) Qt.callLater(positionViewAtBeginning)

                delegate: Item {
                    id: waiting

                    required property int index
                    required property var modelData

                    width: queue.width
                    height: tray.rowHeight

                    PlainLabel {
                        id: preview
                        anchors.left: parent.left
                        anchors.leftMargin: 27
                        anchors.right: remove.left
                        anchors.rightMargin: 2
                        anchors.verticalCenter: parent.verticalCenter
                        text: [waiting.modelData.text || ""].concat((waiting.modelData.attachments || []).map(file => file.name)).filter(word => word.length > 0).join(" · ")
                        font.pixelSize: KodosiTheme.fontFootnote
                        elide: Text.ElideRight
                        ToolTip.visible: hover.hovered && truncated
                        ToolTip.text: text
                        ToolTip.delay: Tip.delay
                        HoverHandler { id: hover }
                    }
                    KIconButton {
                        id: remove
                        anchors.right: parent.right
                        anchors.rightMargin: queue.interactive ? 10 : 3
                        anchors.verticalCenter: parent.verticalCenter
                        glyph: "close"
                        size: 22
                        objectName: "dosi.queued.remove"
                        Accessible.id: objectName
                        Accessible.name: qsTr("Do not send")
                        Accessible.description: preview.text
                        onVisualFocusChanged: if (visualFocus) queue.positionViewAtIndex(waiting.index, ListView.Contain)
                        onClicked: Models.Dosi.unqueue(waiting.modelData.id)
                    }
                }
            }
        }
        RowLayout {
            id: connection

            readonly property bool offline: !Models.Account.online && Models.Dosi.details.shared
            readonly property string problem: Models.Dosi.details.syncProblem || ""

            width: parent.width
            visible: offline || problem.length > 0 || Models.Dosi.state === "connecting"
            spacing: 8
            BreathingDot {
                visible: !connection.offline && !connection.problem
                Layout.leftMargin: 6
                color: KodosiTheme.glowOrange
            }
            Rectangle {
                visible: !connection.offline && connection.problem.length > 0
                Layout.leftMargin: 6
                Layout.preferredWidth: 6
                Layout.preferredHeight: 6
                radius: 3
                color: KodosiTheme.caution
            }
            PlainLabel {
                Layout.fillWidth: true
                text: connection.offline ? qsTranslate("SessionTile", "Offline")
                    : connection.problem || qsTranslate("SessionTile", "Connecting")
                color: KodosiTheme.inkMuted
                font.pixelSize: KodosiTheme.fontFootnote
                wrapMode: Text.Wrap
            }
            KButton {
                visible: connection.offline
                text: qsTranslate("SessionTile", "Try again")
                variant: KButton.Ghost
                compact: true
                objectName: "dosi.retry"
                Accessible.id: objectName
                onClicked: Models.Account.retryConnection()
            }
        }
        NoticePill {
            identifier: "dosi.returned"
            width: parent.width
            text: Models.Dosi.returnedDraft
            visible: text.length > 0
            actionText: qsTranslate("ProjectConversation", "Add to draft")
            onDismissed: Models.Dosi.resolveDraft(false)
            onActionClicked: {
                Models.Dosi.resolveDraft(true)
                field.forceActiveFocus()
                field.cursorPosition = field.length
            }
        }
        Flow {
            visible: Models.Dosi.attachmentNames.length > 0
            width: parent.width
            spacing: 4
            Repeater {
                model: Models.Dosi.attachmentNames
                Row {
                    id: draftFile
                    required property int index
                    required property string modelData
                    ChatFiles {
                        files: [draftFile.modelData]
                        widest: Math.max(50, column.width - 26)
                    }
                    KIconButton {
                        glyph: "close"
                        size: 22
                        enabled: !Models.Dosi.filesHeld
                        Accessible.name: qsTranslate("ChatDock", "Remove")
                        onClicked: Models.Dosi.removeFile(draftFile.index)
                    }
                }
            }
        }
        MentionList {
            width: column.width
            visible: root.mentions.length > 0
            suggestions: root.mentions
            highlighted: root.highlighted
            identifier: "dosi.mention"
            onPicked: target => {
                if (root.mentions.some(agent => agent.id === target.id && agent.name === target.name)) {
                    Mentions.insertAt(field, target)
                    root.dismissed = root.fragment
                }
            }
        }
        Item {
            id: well

            width: column.width
            height: Math.min(150, Math.max(40, field.implicitHeight + 10))

            Behavior on height { NumberAnimation { id: composerResize; duration: KodosiTheme.motionSnappy; easing.type: Easing.OutCubic } }

            ComposerBox {
                anchors.fill: parent
                focused: root.focused
                opacity: boxSpot.hidden ? 0 : 1

                FoldSpot {
                    id: boxSpot
                    anchors.fill: parent
                    key: "box"
                    place: "slot"
                    fill: KodosiTheme.lifted
                    radius: 20
                }
            }
            TapHandler {
                onTapped: field.forceActiveFocus()
            }
            RowLayout {
                anchors.fill: parent
                anchors.margins: 5
                spacing: 4

                Item {
                    Layout.alignment: Qt.AlignBottom
                    implicitWidth: 30
                    implicitHeight: 30

                    DosiFace {
                        id: face

                        readonly property point look: Fold.look(face, !Models.Dosi.busy && !root.focused)

                        anchors.centerIn: parent
                        size: 20
                        mood: Models.Dosi.mood === "resting" && root.focused ? "listening" : Models.Dosi.mood
                        lookX: look.x
                        lookY: look.y
                        opacity: faceSpot.hidden ? 0 : 1

                        FoldSpot {
                            id: faceSpot
                            anchors.fill: parent
                            key: "face"
                            place: "slot"
                        }
                    }
                }
                KScrollView {
                    id: input

                    Layout.fillWidth: true
                    Layout.fillHeight: true
                    contentWidth: availableWidth
                    ScrollBar.vertical.policy: composerResize.running ? ScrollBar.AlwaysOff : ScrollBar.AsNeeded
                    opacity: arrive.progress
                    transform: Arrive { id: arrive; delay: 120; rise: 0 }
                    onVisibleChanged: {
                        if (visible)
                            arrive.play()
                    }

                    ComposerInput {
                        id: field

                        placeholderText: qsTr("Ask Dosi")
                        placeholderTextColor: KodosiTheme.inkFaint
                        color: KodosiTheme.ink
                        selectionColor: KodosiTheme.accent
                        selectedTextColor: KodosiTheme.accentInk
                        font.family: KodosiTheme.fontFamily
                        font.pixelSize: KodosiTheme.fontCallout
                        topPadding: 6
                        bottomPadding: 6
                        leftPadding: 2
                        enabled: Models.Dosi.state !== "unavailable"
                        objectName: "dosi.input"
                        Accessible.id: objectName
                        Accessible.name: qsTr("Ask Dosi")
                        Component.onCompleted: text = Models.Dosi.draft
                        onTextChanged: Models.Dosi.draft = text
                        Keys.onPressed: event => {
                            if (event.matches(StandardKey.Paste))
                                event.accepted = Models.Dosi.pasteFiles()
                        }
                        onSubmitted: {
                            if (!root.complete())
                                Models.Dosi.send()
                        }
                        Keys.onTabPressed: event => event.accepted = root.complete()
                        Keys.onUpPressed: event => event.accepted = root.move(-1)
                        Keys.onDownPressed: event => event.accepted = root.move(1)
                        Keys.onEscapePressed: {
                            if (root.mentions.length)
                                root.dismissed = root.fragment
                            else
                                Models.DesktopState.dosiOpen = false
                        }
                    }
                }
                KIconButton {
                    Layout.alignment: Qt.AlignBottom
                    glyph: "add"
                    size: 30
                    objectName: "dosi.attach"
                    Accessible.id: objectName
                    Accessible.name: qsTr("Attach files")
                    enabled: !Models.Dosi.filesHeld && Models.Dosi.state !== "off" && Models.Dosi.state !== "unavailable"
                    onClicked: Models.DesktopFiles.requestDosiFiles(Models.Dosi.draftVersion)
                }
                Item {
                    Layout.alignment: Qt.AlignBottom
                    implicitWidth: 30
                    implicitHeight: 30

                    StopKey {
                        anchors.fill: parent
                        visible: opacity > 0
                        opacity: root.stops ? 1 : 0
                        objectName: "dosi.stop"
                        Accessible.id: objectName
                        ToolTip.text: Models.Shortcuts.hints.stopDosi ? qsTr("Stop (%1)").arg(Models.Shortcuts.hints.stopDosi) : Accessible.name
                        onClicked: Models.Dosi.stop()

                        Behavior on opacity { NumberAnimation { duration: KodosiTheme.motionSnappy } }
                    }
                    SendKey {
                        anchors.fill: parent
                        visible: !root.stops
                        ready: root.typed && !Models.Dosi.sending && !Models.Dosi.returnedDraft
                        busy: Models.Dosi.sending
                        objectName: "dosi.send"
                        Accessible.id: objectName
                        onClicked: Models.Dosi.send()
                    }
                }
            }
        }
    }
}
