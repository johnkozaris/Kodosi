pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import Kodosi.Models 1.0 as Models

/// The conversation with Dosi.
ThreadView {
    id: root

    property bool listening: false
    property bool thinking: false
    readonly property var details: Models.Dosi.details
    readonly property bool thinkingStarts: Models.Dosi.status.pending && (thread.count === 0 || thread.value(thread.count - 1)?.kind === "person")

    signal composerRequested

    function rowHits(row: var, needle: string): var {
        const has = text => !!text && String(text).toLowerCase().includes(needle)
        const hits = []
        const topWords = row.kind === "work"
            ? []
            : [row.text, row.name, row.fromNote?.name, row.question, row.answered, ...(row.files || []), ...(row.options || []), ...(row.outputs || [])]
        if (topWords.some(has))
            hits.push(row.id || "")
        else if (has(row.fromNote?.text))
            hits.push(row.id + ".note")
        if ((row.thoughts || []).some(has))
            hits.push(row.id + ".thought")
        for (const step of row.steps || []) {
            if ([step.receipt, step.targetValue, step.output, step.text, step.question, step.answered].some(has))
                hits.push(step.id || row.id || "")
        }
        return hits
    }
    function revealHit(row: var, target: string): void {
        Models.Dosi.thread.open(row.id)
        const step = row.steps?.find(step => step.id === target)
        if (step)
            Models.Dosi.thread.open(row.id + (step.itemKind === "question" ? ".decisions" : ".rail"))
        if (target !== row.id)
            Models.Dosi.thread.open(target)
    }

    function think(): void {
        if (!Models.Dosi.status.pending) {
            thinkingDelay.stop()
            thinking = false
        } else if (!thinking && !thinkingDelay.running) {
            if (thinkingStarts)
                thinking = true
            else
                thinkingDelay.restart()
        }
    }
    thread: Models.Dosi.thread
    hitsOf: rowHits
    reveal: revealHit
    draftable: Models.Dosi.status.questions === 0 && Models.Dosi.status.takesMessages
    draft: Models.Dosi.draft
    Accessible.name: qsTr("Conversation with Dosi")
    onDraftWritten: words => {
        Models.Dosi.draft = words
        composerRequested()
    }
    onFindEnded: composerRequested()
    Component.onCompleted: think()

    Connections {
        function onChanged() {
            if (Models.Dosi.empty)
                root.open(null)
            root.think()
        }

        target: Models.Dosi
    }
    Timer {
        id: thinkingDelay
        interval: 600
        onTriggered: root.thinking = Models.Dosi.status.pending
    }

    list.topMargin: 10
    list.bottomMargin: 8
    list.leftMargin: 14
    list.rightMargin: 14
    list.displaced: Transition {
        NumberAnimation { property: "y"; duration: KodosiTheme.motionSpring; easing.type: Easing.OutCubic }
    }
    list.header: Item {
        width: ListView.view.width - 28
        height: root.details.earlier ? 40 : 0
        visible: root.details.earlier === true

        KButton {
            anchors.centerIn: parent
            compact: true
            variant: KButton.Ghost
            iconName: "arrow-up"
            text: qsTr("Earlier")
            enabled: root.details.loadingEarlier !== true
            onClicked: {
                root.list.hold()
                Models.Dosi.loadEarlier()
            }
        }
    }
    list.footer: Column {
        width: ListView.view.width - 28

        Item {
            readonly property real gap: root.thinkingStarts ? 12 : 6

            width: parent.width
            height: visible ? gap + 18 : 0
            visible: root.thinking && Models.Dosi.status.pending
            opacity: thinkingArrive.progress
            transform: Arrive { id: thinkingArrive; rise: 8 }
            onVisibleChanged: {
                if (visible)
                    thinkingArrive.play()
            }

            DosiFace {
                y: parent.gap
                visible: root.thinkingStarts
                size: 20
                mood: Models.Dosi.status.mood
                still: true
            }
            WorkingLabel {
                x: 42
                y: parent.gap
                height: KodosiTheme.scaled(18)
                text: qsTr("thinking")
            }
        }
        Item {
            width: parent.width
            height: away.visible ? 28 : 0

            Row {
                id: away
                x: 28
                anchors.verticalCenter: parent.verticalCenter
                spacing: 7
                visible: Models.Dosi.status.workingOn !== undefined

                KIcon {
                    anchors.verticalCenter: parent.verticalCenter
                    size: KodosiTheme.scaled(11)
                    name: "machines"
                    color: KodosiTheme.inkFaint
                }
                ShimmerText {
                    anchors.verticalCenter: parent.verticalCenter
                    text: Models.Dosi.status.line
                    color: KodosiTheme.inkFaint
                    font.pixelSize: KodosiTheme.fontCaption
                }
            }
        }
    }
    list.delegate: DosiThreadRow {
        onHeld: root.list.hold()
        onLinkActivated: link => row.canvas ? Models.Canvas.follow(row.canvas, link) : Models.Links.follow(link, row.computer || "")
    }

    Column {
        anchors.centerIn: parent
        width: Math.min(parent.width - 48, 300)
        spacing: 14
        visible: Models.Dosi.empty
        opacity: welcome.progress
        transform: Arrive { id: welcome; rise: 8 }
        onVisibleChanged: {
            if (visible)
                welcome.play()
        }

        DosiFace {
            anchors.horizontalCenter: parent.horizontalCenter
            size: 58
            mood: Models.Dosi.status.mood === "resting" && root.listening ? "listening" : Models.Dosi.status.mood
        }
        PlainLabel {
            anchors.horizontalCenter: parent.horizontalCenter
            text: qsTr("Your personal assistant in Kodosi")
            color: KodosiTheme.inkMuted
            font.pixelSize: KodosiTheme.fontCallout
        }
        Column {
            anchors.horizontalCenter: parent.horizontalCenter
            spacing: 6

            Repeater {
                model: [qsTr("What needs me?"), qsTr("Sum up my projects"), qsTr("Tell me when my agents finish")]

                KButton {
                    id: ask

                    required property string modelData
                    required property int index

                    anchors.horizontalCenter: parent.horizontalCenter
                    compact: true
                    text: modelData
                    enabled: Models.Dosi.status.takesMessages
                    opacity: askArrive.progress
                    transform: Arrive { id: askArrive; delay: 200 + ask.index * 60; rise: 6 }
                    onVisibleChanged: {
                        if (visible)
                            askArrive.play()
                    }
                    Component.onCompleted: askArrive.play()
                    onClicked: Models.Dosi.send(modelData)
                }
            }
        }
    }
}
