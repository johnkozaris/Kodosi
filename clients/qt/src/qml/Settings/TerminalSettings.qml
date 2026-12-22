pragma ComponentBehavior: Bound
import Kodosi 1.0
import QtQuick
import QtQuick.Layouts
import Kodosi.Models 1.0 as Models

ColumnLayout {
    id: root

    /// What the person tries out here before it applies to every terminal.
    property Models.terminalSettings draft: Models.DesktopSettings.terminal
    readonly property bool changed: draft !== Models.DesktopSettings.terminal
    readonly property var machineFonts: Models.DesktopSettings.fixedFonts()
    /// With the font in use and the default one, which may be neither.
    readonly property var fonts: Array.from(new Set(machineFonts.concat([Models.DesktopSettings.terminal.fontFamily, "monospace"])))
        .sort((one, other) => one.localeCompare(other))

    function apply(settings: Models.terminalSettings): void {
        Models.DesktopSettings.terminal = settings;
        draft = settings;
    }

    spacing: 18

    Item {
        Layout.fillWidth: true
        implicitHeight: sample.implicitHeight + 28

        Raised { anchors.fill: parent; radius: KodosiTheme.radiusTile; look: KodosiTheme.terminalLook; fill: KodosiTheme.terminalLook.terminal; rim: false; elevation: 2 }
        Column {
            id: sample

            readonly property real leading: root.draft.lineHeight
            readonly property real cellWidth: metrics.averageCharacterWidth
            x: 16
            y: 14
            width: parent.width - 2 * x

            FontMetrics {
                id: metrics

                font.family: root.draft.fontFamily
                font.pixelSize: root.draft.fontSize
            }
            component Prompt: Text {
                text: "~/kodosi ❯"
                color: KodosiTheme.terminalLook.inkFaint
                font: metrics.font
                lineHeight: sample.leading
            }
            Flow {
                width: parent.width
                spacing: sample.cellWidth
                Prompt {}
                Text { text: "claude"; color: KodosiTheme.terminalLook.ink; font: metrics.font; lineHeight: sample.leading }
            }
            Text {
                width: parent.width
                text: "✻ " + qsTr("Welcome back. What are we building?")
                color: KodosiTheme.terminalLook.accent
                font: metrics.font
                lineHeight: sample.leading
                wrapMode: Text.Wrap
            }
            Row {
                spacing: sample.cellWidth
                Prompt { lineHeight: 1 }
                CursorBlock {
                    anchors.bottom: parent.bottom
                    width: root.draft.cursor === 1 ? 2 : sample.cellWidth
                    height: root.draft.cursor === 2 ? 2 : metrics.height
                    blinks: root.draft.blink
                    color: KodosiTheme.terminalLook.accent
                }
            }
        }
    }
    ListGroup {
        Layout.fillWidth: true
        title: qsTr("Text")

        ListRow {
            title: qsTr("Font")

            KButton {
                id: fontKey

                compact: true
                iconName: "chevrons"
                iconTrailing: true
                text: root.draft.fontFamily
                objectName: "panel.settingsView.family"
                Accessible.name: qsTr("Terminal font")
                Accessible.description: root.draft.fontFamily
                onClicked: {
                    if (fontPopover.visible)
                        fontPopover.close();
                    else
                        fontPopover.open();
                }

                LauncherDropdown {
                    id: fontPopover

                    x: fontKey.width - width
                    onOpened: fontList.reset()
                    contentItem: PickerList {
                        id: fontList

                        rows: root.fonts.map(name => ({ id: name, title: name, current: name === root.draft.fontFamily }))
                        listWidth: 280
                        objectName: "panel.settingsView.family.list"
                        Accessible.id: objectName
                        onPicked: id => {
                            root.draft.fontFamily = id;
                            fontPopover.close();
                        }
                        onClosed: fontPopover.close()
                    }
                }
            }
        }
        ListRow {
            title: qsTr("Size")

            KSpinBox {
                Accessible.name: qsTr("Terminal font size")
                from: 8
                objectName: "panel.settingsView.size"
                to: 32
                value: root.draft.fontSize
                onValueModified: root.draft.fontSize = value
            }
        }
        ListRow {
            title: qsTr("Line height")

            KSpinBox {
                Accessible.name: qsTr("Terminal line height")
                editable: false
                from: 80
                objectName: "panel.settingsView.lineHeight"
                stepSize: 5
                to: 200
                value: Math.round(root.draft.lineHeight * 100)
                textFromValue: value => (value / 100).toFixed(2)
                onValueModified: root.draft.lineHeight = value / 100
            }
        }
    }
    ListGroup {
        Layout.fillWidth: true
        title: qsTr("Cursor and scrollback")

        ListRow {
            title: qsTr("Cursor")

            SegmentedPill {
                compact: true
                identifier: "panel.settingsView.cursor"
                options: [
                    { value: 0, label: qsTr("Block") },
                    { value: 1, label: qsTr("Bar") },
                    { value: 2, label: qsTr("Underline") }
                ]
                currentValue: root.draft.cursor
                onActivated: value => root.draft.cursor = value
            }
        }
        SwitchRow {
            title: qsTr("Blink the cursor")
            identifier: "panel.settingsView.blink"
            on: root.draft.blink
            onSwitched: wanted => root.draft.blink = wanted
        }
        ListRow {
            title: qsTr("Scrollback")
            subtitle: qsTr("Lines kept for each terminal")

            KSpinBox {
                Accessible.name: qsTr("Scrollback lines")
                implicitWidth: 150
                from: 100
                objectName: "panel.settingsView.scrollback"
                stepSize: 1000
                to: 100000
                value: root.draft.scrollback
                onValueModified: root.draft.scrollback = value
            }
        }
    }
    RowLayout {
        Layout.fillWidth: true
        spacing: 8

        Item { Layout.fillWidth: true }
        KButton {
            objectName: "panel.settingsView.reset"
            text: qsTr("Defaults")
            variant: KButton.Ghost

            onClicked: root.apply(Models.DesktopSettings.usualTerminal)
        }
        KButton {
            variant: KButton.Ghost
            text: qsTr("Revert")
            visible: root.changed
            onClicked: root.draft = Models.DesktopSettings.terminal
        }
        KButton {
            objectName: "panel.settingsView.apply-terminal-settings"
            variant: KButton.Primary
            visible: root.changed
            text: qsTr("Apply")

            onClicked: root.apply(root.draft)
        }
    }
    ListGroup {
        Layout.fillWidth: true
        title: qsTr("Look")

        SwitchRow {
            title: qsTr("Keep terminals dark")
            identifier: "settings.keepTerminalsDark"
            on: Models.DesktopSettings.keepsTerminalsDark
            onSwitched: wanted => Models.DesktopSettings.keepsTerminalsDark = wanted
        }
        ListRow {
            title: qsTr("Title")

            SegmentedPill {
                compact: true
                identifier: "settings.terminal.title"
                options: [
                    { value: false, label: qsTr("Name") },
                    { value: true, label: qsTr("Summary") }
                ]
                currentValue: Models.DesktopSettings.summaryFirst
                onActivated: value => Models.DesktopSettings.summaryFirst = value
            }
        }
    }
    ListGroup {
        Layout.fillWidth: true
        footer: qsTr("A session on a new branch gets its own folder. When the session ends, Kodosi deletes it if nothing changed.")

        ListRow {
            title: qsTr("Branch folders")
            subtitle: Models.DesktopSettings.branchFolder || qsTr("Beside the repository")

            KButton {
                objectName: "panel.settingsView.branchFolder.reset"
                compact: true
                text: qsTr("Beside the repository")
                variant: KButton.Ghost
                visible: Models.DesktopSettings.branchFolder.length > 0

                onClicked: Models.DesktopSettings.branchFolder = ""
            }
            KButton {
                objectName: "panel.settingsView.branchFolder"
                compact: true
                text: qsTr("Choose…")

                onClicked: Models.DesktopFiles.requestDirectory("branches", Models.DesktopSettings.branchFolder || Models.DesktopSettings.workingDirectory)
            }
        }
    }
    Connections {
        function onDirectoryPicked(purpose: string, path: string) {
            if (purpose === "branches")
                Models.DesktopSettings.branchFolder = path;
        }

        target: Models.DesktopFiles
    }
}
