pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import QtQuick.Layouts
import Kodosi.Models 1.0 as Models

/// What an agent did between two answers: one line that opens to its steps, its thoughts and the files that it changed.
Column {
    id: root

    required property var line
    required property Models.SessionChat chat
    required property Look look
    property string findTarget: ""
    property bool locating: false
    readonly property Models.Transcript thread: chat.thread
    readonly property bool open: thread.opened.includes(line.id)
    readonly property bool railOpen: thread.opened.includes(line.id + ".rail")
    readonly property bool thoughtOpen: thread.opened.includes(line.id + ".thought")
    readonly property bool filesOpen: thread.opened.includes(line.id + ".files")
    readonly property bool asks: line.indicator === "question"
    readonly property var reasoning: line.reasoning || []
    readonly property bool thoughtOnly: line.stepsCount === 0 && reasoning.length > 0
    readonly property var changedFiles: line.changedFiles || []
    readonly property var railEntries: line.railEntries || []
    readonly property bool hasChips: (line.failedCount || 0) > 0 || reasoning.length > 0 || changedFiles.length > 0 || (line.helpersCount || 0) > 0
    readonly property bool showRail: !hasChips || railOpen

    signal held()
    signal stepLocated(Item step)
    signal linkActivated(string link)
    signal pictureOpened(string name)

    function toggle(id: string): void {
        root.held()
        root.thread.toggle(id)
    }
    function showStep(id: string): void {
        root.held()
        root.thread.open(root.line.id + ".rail")
        root.thread.open(id)
    }

    spacing: 6

    // The outer ListView positions an entire group, which can span many screens.
    onLocatingChanged: if (locating) Qt.callLater(locateStep)
    function locateStep(): void {
        if (!locating || !open)
            return
        rail.forceLayout()
        details.forceLayout()
        root.forceLayout()
        const index = railEntries.findIndex(step => step.id === findTarget
            || (step.kind === "fileBatch" && findTarget.startsWith(step.id + ":")))
        const part = findTarget === line.id + ".thought" ? thought : index >= 0 ? steps.itemAt(index) : null
        if (part)
            stepLocated(part)
    }

    TrailHeader {
        width: Math.min(implicitWidth, root.width)
        words: root.line.summary || ""
        open: root.open
        sign: root.asks ? question : null
        failed: root.line.failedCount || 0
        duration: root.line.duration || ""
        ink: root.asks ? root.look.accent : root.look.inkFaint
        look: root.look
        onClicked: root.toggle(root.line.id)

        Component {
            id: question

            ChatWorkSign {
                mark: "question"
                glyph: "ask"
                size: 10
                look: root.look
            }
        }
    }

    ChatPictures {
        chat: root.chat
        kind: "preview"
        pictures: root.line.pictures || []
        room: root.width
        look: root.look
        onOpened: name => root.pictureOpened(name)
    }

    RowLayout {
        visible: !!root.line.pictureFiles && (!root.open || !root.showRail)
        width: root.width
        spacing: 6
        KIcon {
            name: "picture"
            color: root.look.inkMuted
            size: 14
        }
        Caption {
            Layout.fillWidth: true
            text: root.line.pictureFiles || ""
            font.family: "monospace"
            color: root.look.inkMuted
            elide: Text.ElideMiddle
        }
    }

    Column {
        id: details
        visible: root.open
        width: root.width
        spacing: 8

        Flow {
            visible: root.hasChips && !root.thoughtOnly
            width: parent.width
            spacing: 5

            TrailChip {
                visible: (root.line.failedCount || 0) > 0
                look: root.look
                caution: true
                text: qsTr("%n failed", "", root.line.failedCount || 0)
                onClicked: root.showStep(root.line.firstFailed || "")
            }
            TrailChip {
                visible: root.reasoning.length > 0
                look: root.look
                active: root.thoughtOpen
                text: qsTr("Thought")
                onClicked: root.toggle(root.line.id + ".thought")
            }
            TrailChip {
                visible: root.changedFiles.length > 0
                look: root.look
                active: root.filesOpen
                text: root.changedFiles.length === 1
                    ? (root.changedFiles[0].name || "")
                    : qsTr("Changed %n files", "", root.changedFiles.length)
                change: ({ added: root.line.changedAdded, removed: root.line.changedRemoved })
                onClicked: root.toggle(root.line.id + ".files")
            }
            TrailChip {
                visible: (root.line.helpersCount || 0) > 0
                look: root.look
                text: qsTr("%n helpers", "", root.line.helpersCount || 0)
                onClicked: root.showStep(root.line.firstHelper || "")
            }
            TrailFold {
                visible: root.railEntries.length > 0
                open: root.railOpen
                count: root.line.stepsCount || 0
                look: root.look
                onClicked: root.toggle(root.line.id + ".rail")
            }
        }

        Loader {
            id: thought
            active: root.open && (root.thoughtOnly || (root.thoughtOpen && root.reasoning.length > 0))
            visible: active
            width: parent.width
            sourceComponent: TrailThought {
                thoughts: root.reasoning
                look: root.look
                onLinkActivated: link => root.linkActivated(link)
            }
        }

        Loader {
            active: root.filesOpen && root.changedFiles.length > 0
            visible: active
            width: parent.width
            sourceComponent: ChangedFiles {
                files: root.changedFiles
                look: root.look
                onHeld: root.held()
            }
        }

        StepRail {
            id: rail

            visible: root.showRail && root.railEntries.length > 0
            width: parent.width
            look: root.look

            Repeater {
                id: steps
                model: Models.KeyedList { values: root.open && root.showRail ? root.railEntries : [] }
                onCountChanged: if (root.locating) Qt.callLater(root.locateStep)

                Loader {
                    id: entry

                    required property var modelData

                    width: parent.width
                    sourceComponent: modelData.kind === "fileBatch" ? batch : step

                    Component {
                        id: step

                        ChatStep {
                            step: entry.modelData
                            chat: root.chat
                            look: root.look
                            onHeld: root.held()
                            onLinkActivated: link => root.linkActivated(link)
                            onPictureOpened: name => root.pictureOpened(name)
                        }
                    }
                    Component {
                        id: batch

                        ChangedFileBatch {
                            batch: entry.modelData
                            open: root.thread.opened.includes(entry.modelData.id)
                            look: root.look
                            findTarget: root.findTarget
                            onToggled: root.toggle(entry.modelData.id)
                            onHeld: root.held()
                        }
                    }
                }
            }
        }
    }
}
