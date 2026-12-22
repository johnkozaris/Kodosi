pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import QtQuick.Layouts
import Kodosi.Models 1.0 as Models

Column {
    id: root

    required property var row
    readonly property Models.Transcript thread: Models.Dosi.thread
    readonly property bool open: thread.opened.includes(row.id)
    readonly property bool railOpen: thread.opened.includes(row.id + ".rail")
    readonly property bool thoughtOpen: thread.opened.includes(row.id + ".thought")
    readonly property bool decisionsOpen: thread.opened.includes(row.id + ".decisions")
    readonly property bool filesOpen: thread.opened.includes(row.id + ".files")
    readonly property var steps: row.steps || []
    readonly property var touched: row.touched || []
    readonly property var thoughts: row.thoughts || []
    readonly property var decisions: row.decisions || []
    readonly property var changedFiles: row.changedFiles || []
    readonly property int failedCount: row.failedCount || 0
    readonly property bool running: row.running === true
    readonly property bool hasChips: failedCount > 0 || thoughts.length > 0 || touched.length > 0 || decisions.length > 0 || changedFiles.length > 0

    signal held
    signal linkActivated(string link)

    function toggle(id: string): void {
        root.held()
        root.thread.toggle(id)
    }
    function reveal(tool: var): void {
        if (tool.onCanvas)
            Models.Dosi.show(tool.item, tool.canvasId, tool.key)
        else if (tool.targetKind === "url")
            linkActivated(tool.targetValue)
        else
            Models.Dosi.open(tool.targetKind, tool.targetValue)
    }

    spacing: 6

    TrailHeader {
        width: Math.min(implicitWidth, root.width)
        words: root.row.summary || ""
        open: root.open
        sign: root.running || (root.row.marks || []).length > 0 ? marks : null
        failed: root.failedCount
        duration: root.row.duration || ""
        ink: root.running ? KodosiTheme.ink : KodosiTheme.inkMuted
        onClicked: root.toggle(root.row.id)

        Component {
            id: marks

            Row {
                spacing: 6

                Row {
                    anchors.verticalCenter: parent.verticalCenter
                    spacing: -4

                    Repeater {
                        model: root.row.marks || []

                        Item {
                            id: mark

                            required property var modelData
                            required property int index

                            z: -index
                            width: mini.implicitWidth
                            height: 14

                            DosiMini {
                                id: mini
                                tool: mark.modelData
                            }
                            Rectangle {
                                anchors.fill: parent
                                anchors.margins: -1.5
                                radius: 5.5
                                color: "transparent"
                                border.width: 1.5
                                border.color: KodosiTheme.ground
                            }
                        }
                    }
                }
                Spinner {
                    visible: root.running
                    anchors.verticalCenter: parent.verticalCenter
                    size: 10
                }
            }
        }
    }

    Column {
        visible: root.open
        width: root.width
        spacing: 8

        Flow {
            visible: root.hasChips
            width: parent.width
            spacing: 5

            TrailChip {
                visible: root.failedCount > 0
                caution: true
                text: qsTranslate("ChatWork", "%n failed", "", root.failedCount)
                onClicked: {
                    root.held()
                    root.thread.open(root.row.id + ".rail")
                    root.thread.open(root.steps.find(step => step.status === "failed")?.id ?? "")
                }
            }
            TrailChip {
                visible: root.thoughts.length > 0
                active: root.thoughtOpen
                text: qsTranslate("ChatWork", "Thought")
                onClicked: root.toggle(root.row.id + ".thought")
            }
            Repeater {
                model: root.touched

                TrailChip {
                    id: target

                    required property var modelData

                    opens: true
                    text: modelData.label || modelData.value || ""
                    onClicked: Models.Dosi.open(modelData.kind, modelData.value)

                    DosiMini { tool: target.modelData.tool || ({}) }
                }
            }
            TrailChip {
                visible: root.decisions.length > 0
                active: root.decisionsOpen
                text: qsTranslate("ChatWords", "%n decisions", "", root.decisions.length)
                onClicked: root.toggle(root.row.id + ".decisions")

                KIcon {
                    size: KodosiTheme.scaled(10)
                    name: "check"
                    color: KodosiTheme.ready
                }
            }
            TrailChip {
                visible: root.changedFiles.length > 0
                active: root.filesOpen
                text: qsTranslate("ChatWork", "Changed %n files", "", root.changedFiles.length)
                onClicked: root.toggle(root.row.id + ".files")
            }
            TrailFold {
                visible: root.steps.length > 0
                open: root.railOpen
                count: root.row.stepCount || 0
                onClicked: root.toggle(root.row.id + ".rail")
            }
        }

        Loader {
            active: root.thoughtOpen && root.thoughts.length > 0
            visible: active
            width: parent.width
            sourceComponent: TrailThought { thoughts: root.thoughts }
        }
        Loader {
            active: root.decisionsOpen && root.decisions.length > 0
            visible: active
            width: parent.width
            sourceComponent: Listed {
                spacing: 6

                Repeater {
                    model: root.decisions

                    Column {
                        id: decision

                        required property var modelData

                        width: parent.width
                        spacing: 2

                        PlainLabel {
                            width: parent.width
                            text: decision.modelData.question || ""
                            color: KodosiTheme.inkFaint
                            font.pixelSize: KodosiTheme.fontCaption
                            wrapMode: Text.WordWrap
                        }
                        Row {
                            spacing: 5

                            KIcon {
                                anchors.verticalCenter: parent.verticalCenter
                                size: 10
                                name: decision.modelData.skipped ? "empty" : "check"
                                color: decision.modelData.skipped ? KodosiTheme.inkFaint : KodosiTheme.ready
                            }
                            PlainLabel {
                                anchors.verticalCenter: parent.verticalCenter
                                text: decision.modelData.answered || ""
                                color: KodosiTheme.ink
                                font.pixelSize: KodosiTheme.fontFootnote
                            }
                        }
                    }
                }
            }
        }
        Loader {
            active: root.filesOpen && root.changedFiles.length > 0
            visible: active
            width: parent.width
            sourceComponent: Listed {
                spacing: 4

                Repeater {
                    model: root.changedFiles

                    Row {
                        id: fileRow

                        required property var modelData

                        width: parent.width
                        spacing: 6

                        KIcon {
                            anchors.verticalCenter: parent.verticalCenter
                            size: 10
                            name: fileRow.modelData.action === "write" ? "compose" : "edit"
                            color: KodosiTheme.inkFaint
                        }
                        PlainLabel {
                            anchors.verticalCenter: parent.verticalCenter
                            width: parent.width - 16
                            text: fileRow.modelData.path || ""
                            color: KodosiTheme.ink
                            font.family: "monospace"
                            font.pixelSize: KodosiTheme.fontCaption
                            elide: Text.ElideLeft
                        }
                    }
                }
            }
        }
        StepRail {
            visible: (!root.hasChips || root.railOpen) && root.steps.length > 0
            width: parent.width

            Repeater {
                model: root.open && (!root.hasChips || root.railOpen) ? root.steps : []

                StepLine {
                    required property var modelData

                    width: parent.width
                    step: modelData
                }
            }
        }
    }

    component Listed: Well {
        default property alias entries: list.data
        property alias spacing: list.spacing

        implicitHeight: list.implicitHeight + 20
        radius: KodosiTheme.radiusSm

        Column {
            id: list

            x: 10
            y: 10
            width: parent.width - 20
        }
    }

    component StepLine: Column {
        id: line

        required property var step
        readonly property string itemKind: step.itemKind || "tool"
        readonly property bool expanded: step.hasOutput === true && root.thread.opened.includes(step.id)
        readonly property bool failed: step.status === "failed"
        readonly property bool isSigil: step.targetKind === "terminal" || step.targetKind === "project" || step.targetKind === "agent"

        spacing: 4

        Item {
            visible: line.itemKind === "tool"
            width: line.width
            height: KodosiTheme.scaled(28)

            StepMark {
                framed: line.failed || !line.isSigil

                DosiMini {
                    visible: !line.failed && line.isSigil
                    anchors.centerIn: parent
                    tool: line.step
                }
                KIcon {
                    visible: line.failed
                    anchors.centerIn: parent
                    size: 11
                    name: "warning"
                    solid: true
                    color: KodosiTheme.caution
                }
                KIcon {
                    visible: !line.failed && !line.isSigil
                    anchors.centerIn: parent
                    size: 10
                    name: line.step.targetKind === "url" ? "web"
                        : line.step.targetKind === "file" ? "doc"
                        : line.step.targetKind === "query" ? "search"
                        : line.step.targetKind === "command" ? "prompt"
                        : line.step.icon || "tools"
                    color: KodosiTheme.inkMuted
                }
            }

            RowLayout {
                anchors.fill: parent
                spacing: 6

                KKey {
                    Layout.fillWidth: true
                    Layout.fillHeight: true
                    enabled: line.step.hasOutput === true || line.step.openable === true
                    tip: line.step.targetValue || ""
                    Accessible.name: line.step.receipt || ""
                    onClicked: line.step.hasOutput === true ? root.toggle(line.step.id) : root.reveal(line.step)

                    background: Rectangle { color: "transparent" }
                    contentItem: RowLayout {
                        spacing: 6

                        PlainLabel {
                            Layout.fillWidth: true
                            text: line.step.receipt || ""
                            color: line.step.running || line.failed ? KodosiTheme.ink : KodosiTheme.inkMuted
                            font.family: "monospace"
                            font.pixelSize: KodosiTheme.fontCaption
                            elide: Text.ElideMiddle
                        }
                        Spinner {
                            visible: line.step.running === true
                            size: 10
                        }
                        Rectangle {
                            visible: line.failed
                            Layout.preferredWidth: 6
                            Layout.preferredHeight: 6
                            radius: 3
                            color: KodosiTheme.caution
                        }
                        FoldTriangle {
                            visible: line.step.hasOutput === true
                            size: KodosiTheme.scaled(9)
                            open: line.expanded
                        }
                    }
                }
                KKey {
                    visible: line.step.openable === true
                    implicitWidth: 22
                    implicitHeight: KodosiTheme.scaled(24)
                    tip: line.step.targetValue || ""
                    onClicked: root.reveal(line.step)

                    background: Rectangle { color: "transparent" }
                    contentItem: Item {
                        KIcon {
                            anchors.centerIn: parent
                            size: KodosiTheme.scaled(10)
                            name: "open"
                            color: KodosiTheme.inkFaint
                        }
                    }
                }
            }
        }
        CodeWell {
            visible: line.expanded
            width: line.width
            output: line.step.output || ""
            look: KodosiTheme.look
        }
        KReadOnlyText {
            visible: line.itemKind === "text"
            width: line.width
            text: line.step.text || ""
            color: KodosiTheme.inkMuted
            font.pixelSize: KodosiTheme.fontFootnote
            wrapMode: Text.Wrap
        }
        Item {
            visible: line.itemKind === "question"
            width: line.width
            height: Math.max(KodosiTheme.scaled(28), qLabel.implicitHeight + 6)

            StepMark {
                KIcon {
                    anchors.centerIn: parent
                    size: 10
                    name: line.step.skipped ? "empty" : "check"
                    color: line.step.skipped ? KodosiTheme.inkFaint : KodosiTheme.ready
                }
            }
            PlainLabel {
                id: qLabel
                anchors.verticalCenter: parent.verticalCenter
                width: parent.width
                text: (line.step.question || "") + " → " + (line.step.answered || "")
                color: KodosiTheme.inkMuted
                font.pixelSize: KodosiTheme.fontFootnote
                wrapMode: Text.WordWrap
            }
        }
    }
}
