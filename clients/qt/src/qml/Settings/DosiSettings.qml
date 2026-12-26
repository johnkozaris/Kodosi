pragma ComponentBehavior: Bound
import Kodosi 1.0
import QtQuick
import QtQuick.Layouts
import Kodosi.Models 1.0 as Models

ColumnLayout {
    id: root

    required property KScrollView page
    readonly property var details: Models.Dosi.details
    readonly property var choice: details.setup || ({})
    readonly property var installed: details.agents || []
    readonly property string agent: choice.agent || installed[0] || ""
    readonly property var setup: (choice.picks || []).find(entry => entry.agent === agent) || ({})
    readonly property var info: Models.Launcher.agents.find(entry => entry.agent === agent) || null
    readonly property var modelSet: info?.models ?? null
    readonly property var efforts: modelSet ? Models.Launcher.efforts(modelSet, setup.model || "") : []
    property bool saved: false

    function choose(next: var): void {
        Models.Dosi.choose(Object.assign({ type: "pick", agent: agent, account: setup.account || "", model: setup.model || "", effort: setup.effort || "" }, next))
    }

    spacing: 22

    Models.AgentsLook {
        launcher: Models.Launcher
        models: root.agent
        active: root.visible
    }
    Connections {
        function onSaved() {
            root.saved = true
            savedLife.restart()
        }

        target: Models.Dosi
    }
    Timer {
        id: savedLife
        interval: 2000
        onTriggered: root.saved = false
    }

    RowLayout {
        Layout.fillWidth: true
        spacing: 14

        DosiFace {
            size: 52
            mood: Models.Dosi.status.mood
        }
        ColumnLayout {
            Layout.fillWidth: true
            spacing: 4

            PlainLabel {
                text: "Dosi"
                font.pixelSize: KodosiTheme.fontTitle
                font.weight: Font.DemiBold
            }
            Footnote {
                Layout.fillWidth: true
                text: qsTr("Your personal assistant in Kodosi")
            }
        }
        SegmentedPill {
            visible: Models.Dosi.on && root.installed.length > 1
            compact: true
            options: root.installed.map(entry => ({ value: entry, label: Models.Agents.label(entry) }))
            currentValue: root.agent
            onActivated: value => Models.Dosi.choose({ type: "tab", agent: value })
        }
    }
    ListGroup {
        Layout.fillWidth: true

        SwitchRow {
            iconName: "dosi"
            tint: KodosiTheme.tileOrange
            title: qsTr("Use Dosi")
            subtitle: qsTr("On this computer")
            on: Models.Dosi.on
            onSwitched: wanted => Models.Dosi.use(wanted)
        }
    }
    ColumnLayout {
        Layout.fillWidth: true
        visible: Models.Dosi.on && root.agent.length > 0
        spacing: 8

        ListGroup {
            Layout.fillWidth: true

            ListRow {
                title: Models.Agents.label(root.agent)
                subtitle: qsTr("Account")
                leading: AgentMark { program: root.agent; size: 28 }

                KPicker {
                    values: [{ value: "", label: qsTr("Default") }].concat((root.info ? root.info.accounts : [])
                        .filter(entry => entry.name !== "default")
                        .map(entry => ({ value: entry.name, label: entry.identity || entry.name })))
                    current: root.setup.account || ""
                    onPicked: value => root.choose({ account: value })
                }
            }
            ListRow {
                iconName: "chip"
                tint: KodosiTheme.tilePurple
                title: qsTr("Model")

                KPicker {
                    values: [{ value: "", label: qsTr("The agent's choice") }].concat((root.modelSet ? root.modelSet.models : [])
                        .map(entry => ({ value: entry.id, label: entry.label })))
                    current: root.setup.model || ""
                    onPicked: value => root.choose({ model: value })
                }
            }
            ListRow {
                visible: root.efforts.length > 0
                iconName: "gauge"
                tint: KodosiTheme.tileOrange
                title: qsTr("Effort")

                KPicker {
                    values: [{ value: "", label: qsTr("The agent's choice") }].concat(root.efforts
                        .map(id => ({ value: id, label: Models.Agents.effort(id) })))
                    current: root.setup.effort || ""
                    onPicked: value => root.choose({ effort: value })
                }
            }
        }
        RowLayout {
            Layout.fillWidth: true
            Layout.leftMargin: 4
            Layout.rightMargin: 4
            spacing: 6

            Caption {
                text: qsTr("Dosi uses these from your next message.")
                wraps: true
            }
            Row {
                spacing: 4
                opacity: root.saved ? 1 : 0
                scale: root.saved ? 1 : 0.9

                Behavior on opacity { NumberAnimation { duration: KodosiTheme.motionFade; easing.type: Easing.OutCubic } }
                Behavior on scale { NumberAnimation { duration: KodosiTheme.motionSnappy; easing.type: Easing.OutCubic } }

                KIcon {
                    anchors.verticalCenter: parent.verticalCenter
                    size: KodosiTheme.scaled(11)
                    name: "check"
                    color: KodosiTheme.ready
                }
                Caption {
                    anchors.verticalCenter: parent.verticalCenter
                    text: qsTr("Saved")
                    color: KodosiTheme.ready
                }
            }
        }
    }
    ListGroup {
        Layout.fillWidth: true
        visible: Models.Dosi.on && root.agent.length === 0
        footer: qsTr("Dosi runs on Claude Code, Codex, or Copilot CLI.")

        Repeater {
            model: Models.Launcher.agents.filter(entry => entry.dosi === true)

            ListRow {
                id: offer

                required property var modelData

                title: Models.Agents.label(modelData.agent)
                subtitle: modelData.install || ""
                leading: AgentMark { program: offer.modelData.agent; size: 28; asleep: true }

                KIconButton {
                    glyph: "copy"
                    size: 26
                    Accessible.name: qsTr("Copy the command")
                    onClicked: Models.DesktopFiles.copyText(offer.modelData.install)
                }
                AgentInstallKey {
                    launcher: Models.Launcher
                    agent: offer.modelData
                }
            }
        }
    }
    Repeater {
        model: Models.Dosi.on && root.agent.length === 0
            ? Models.Launcher.agents.filter(entry => entry.dosi === true && !!entry.task?.failure) : []

        PlainLabel {
            required property var modelData

            text: modelData.task.failure.message
            wraps: true
            padding: 10
            leftPadding: 12
            font.pixelSize: KodosiTheme.fontFootnote
            background: Raised { radius: KodosiTheme.radiusMd }
        }
    }
    component FileEditor: ColumnLayout {
        id: field

        required property Models.DosiFile file
        readonly property bool memory: file === Models.Dosi.memory
        readonly property string title: memory ? qsTr("Memory") : qsTr("Instructions")
        readonly property var usage: memory && editing ? Models.Dosi.memoryUsage(file.text) : null
        property bool editing: false
        readonly property bool loaded: file.loaded
        readonly property bool shown: visible

        onLoadedChanged: if (!loaded) editing = false
        onShownChanged: if (shown) file.load()
        Component.onCompleted: editing = file.dirty

        Layout.fillWidth: true
        visible: Models.Dosi.on
        spacing: 8

        ListGroup {
            Layout.fillWidth: true
            footer: !field.editing || field.file.message.length > 0 ? "" : field.memory ? qsTr("Saved in MEMORY.md and synced across your computers.") : qsTr("Saved in SOUL.md and synced across your computers.")

            ListRow {
                iconName: field.memory ? "history" : "doc-plain"
                tint: field.memory ? KodosiTheme.tilePurple : KodosiTheme.tileBlue
                title: field.title
                subtitle: field.file.edited ? qsTr("Yours") : field.memory ? qsTr("Empty") : qsTr("Standard")

                RowLayout {
                    spacing: 6

                    KButton {
                        visible: field.editing && field.file.edited
                        compact: true
                        variant: KButton.Ghost
                        text: field.memory ? qsTr("Clear") : qsTr("Use the standard ones")
                        enabled: !field.file.saving
                        onClicked: field.file.restore()
                    }
                    KButton {
                        visible: field.editing && field.file.dirty
                        compact: true
                        variant: KButton.Primary
                        text: qsTr("Save")
                        enabled: !field.file.saving && (!field.usage || field.usage.valid)
                        onClicked: field.file.save()
                    }
                    KButton {
                        visible: !(field.editing && field.file.dirty)
                        compact: true
                        text: field.editing ? qsTr("Done") : qsTr("Edit")
                        enabled: field.loaded
                        onClicked: {
                            field.editing = !field.editing
                            if (field.editing)
                                field.file.load()
                        }
                    }
                }
            }
        }
        Item {
            Layout.fillWidth: true
            Layout.preferredHeight: Math.min(field.memory ? 360 : 420, Math.max(field.memory ? 180 : 240, input.implicitHeight + 22))
            visible: field.editing && field.loaded
            opacity: unfold.progress
            transform: Arrive { id: unfold; rise: 6 }
            onVisibleChanged: {
                if (visible)
                    unfold.play()
            }

            Well {
                anchors.fill: parent
                radius: KodosiTheme.radiusLg
            }
            EditorScrollView {
                anchors.fill: parent
                anchors.margins: 10
                page: root.page
                editor: input

                KTextArea {
                    id: input
                    draft: field.file.text
                    onEdited: words => field.file.text = words
                    font.family: "monospace"
                    font.pixelSize: KodosiTheme.fontFootnote
                    Accessible.name: field.title
                }
            }
        }
        Caption {
            Layout.fillWidth: true
            Layout.leftMargin: 4
            Layout.rightMargin: 4
            visible: !!field.usage && field.loaded
            text: field.usage ? qsTr("%1/%2 lines · %3/%4 KB")
                .arg(field.usage.lines)
                .arg(field.usage.maxLines)
                .arg((field.usage.bytes / 1024).toFixed(1))
                .arg(field.usage.maxBytes / 1024) : ""
            color: field.usage && !field.usage.valid ? KodosiTheme.danger : KodosiTheme.inkFaint
        }
        RowLayout {
            Layout.fillWidth: true
            visible: field.file.message.length > 0

            PlainLabel {
                text: field.file.message
                color: KodosiTheme.danger
                wraps: true
            }
            KButton {
                compact: true
                text: field.file.dirty ? qsTr("Discard edits and reload") : qsTr("Try again")
                enabled: !field.file.saving
                onClicked: field.file.load(true)
            }
        }
    }

    FileEditor { file: Models.Dosi.instructions }
    FileEditor { file: Models.Dosi.memory }
    ListGroup {
        Layout.fillWidth: true
        visible: Models.Dosi.on

        ListRow {
            iconName: "folder"
            tint: KodosiTheme.tileBlue
            title: qsTr("Dosi's folder")
            subtitle: root.details.folder || ""

            KButton {
                compact: true
                text: qsTr("Open")
                enabled: (root.details.folder || "").length > 0
                onClicked: Models.DesktopFiles.openPath(root.details.folder)
            }
        }
        ListRow {
            iconName: "chat"
            tint: KodosiTheme.tileBlue
            title: qsTr("Chat")
            subtitle: root.details.conversation || ""

            KButton {
                compact: true
                text: qsTr("New chat")
                enabled: !Models.Dosi.empty
                onClicked: newChat.toggle()

                KeyPopup {
                    id: newChat
                    trailing: true
                    gap: 8
                    sourceComponent: DosiNewChat {}
                }
            }
        }
        ListRow {
            iconName: "unrestricted"
            tint: KodosiTheme.tileAmber
            title: qsTr("Full access")
            subtitle: qsTr("Dosi uses all its agent's tools without asking.")
        }
    }
}
