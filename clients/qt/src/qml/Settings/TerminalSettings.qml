pragma ComponentBehavior: Bound
import Kodosi 1.0
import QtQuick
import QtQuick.Layouts
import Kodosi.Models 1.0 as Models

ColumnLayout {
    id: root

    readonly property bool changed: fontFamily !== Models.DesktopSettings.fontFamily || size.value !== Models.DesktopSettings.fontSize
        || cursorStyle !== Models.DesktopSettings.cursorStyle || scrollback.value !== Models.DesktopSettings.scrollbackLines
        || cursorBlink !== Models.DesktopSettings.cursorBlink || lineHeight.value !== storedLineHeight
    readonly property int storedLineHeight: Math.round(Models.DesktopSettings.lineHeight * 100)
    property string fontFamily: Models.DesktopSettings.fontFamily
    /// The fixed-width fonts of this machine, with the font in use and the default one, which may be neither.
    readonly property var machineFonts: Models.DesktopSettings.fixedFonts()
    readonly property var fonts: Array.from(new Set(machineFonts.concat([fontFamily, Models.DesktopSettings.fontFamily, "monospace"])))
        .sort((one, other) => one.localeCompare(other))
    property int cursorStyle: Models.DesktopSettings.cursorStyle
    property bool cursorBlink: Models.DesktopSettings.cursorBlink

    function revert(): void {
        fontFamily = Models.DesktopSettings.fontFamily;
        size.value = Models.DesktopSettings.fontSize;
        lineHeight.value = storedLineHeight;
        cursorStyle = Models.DesktopSettings.cursorStyle;
        scrollback.value = Models.DesktopSettings.scrollbackLines;
        cursorBlink = Models.DesktopSettings.cursorBlink;
    }

    spacing: 18

    Connections {
        function onSettingsChanged() {
            root.revert();
        }

        target: Models.DesktopSettings
    }
    Item {
        Layout.fillWidth: true
        implicitHeight: sample.implicitHeight + 28

        Raised { anchors.fill: parent; radius: KodosiTheme.radiusTile; look: KodosiTheme.terminalLook; fill: KodosiTheme.terminalLook.terminal; rim: false; elevation: 2 }
        Column {
            id: sample

            readonly property real leading: lineHeight.value / 100
            readonly property real cellWidth: metrics.advanceWidth("M")
            x: 16
            y: 14
            width: parent.width - 2 * x

            FontMetrics {
                id: metrics

                font.family: root.fontFamily
                font.pixelSize: size.value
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
                    width: root.cursorStyle === 1 ? 2 : sample.cellWidth
                    height: root.cursorStyle === 2 ? 2 : metrics.height
                    blinks: root.cursorBlink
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
                text: root.fontFamily
                objectName: "panel.settingsView.family"
                Accessible.id: objectName
                Accessible.name: qsTr("Terminal font")
                Accessible.description: root.fontFamily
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

                        rows: root.fonts.map(name => ({ id: name, title: name, current: name === root.fontFamily }))
                        listWidth: 280
                        objectName: "panel.settingsView.family.list"
                        Accessible.id: objectName
                        onPicked: id => {
                            root.fontFamily = id;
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
                id: size

                Accessible.id: objectName
                Accessible.name: qsTr("Terminal font size")
                from: 8
                objectName: "panel.settingsView.size"
                to: 32
                value: Models.DesktopSettings.fontSize
            }
        }
        ListRow {
            title: qsTr("Line height")

            KSpinBox {
                id: lineHeight

                Accessible.id: objectName
                Accessible.name: qsTr("Terminal line height")
                editable: false
                from: 80
                objectName: "panel.settingsView.lineHeight"
                stepSize: 5
                to: 200
                value: root.storedLineHeight
                textFromValue: value => (value / 100).toFixed(2)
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
                currentValue: root.cursorStyle
                onActivated: value => root.cursorStyle = value
            }
        }
        SwitchRow {
            title: qsTr("Blink the cursor")
            identifier: "panel.settingsView.blink"
            on: root.cursorBlink
            onSwitched: wanted => root.cursorBlink = wanted
        }
        ListRow {
            title: qsTr("Scrollback")
            subtitle: qsTr("Lines kept for each terminal")

            KSpinBox {
                id: scrollback

                Accessible.id: objectName
                Accessible.name: qsTr("Scrollback lines")
                implicitWidth: 150
                from: 100
                objectName: "panel.settingsView.scrollback"
                stepSize: 1000
                to: 100000
                value: Models.DesktopSettings.scrollbackLines
            }
        }
    }
    RowLayout {
        Layout.fillWidth: true
        spacing: 8

        PlainLabel {
            Layout.fillWidth: true
            color: KodosiTheme.danger
            font.pixelSize: KodosiTheme.fontFootnote
            text: Models.DesktopSettings.settingsError
            wrapMode: Text.WordWrap
        }
        KButton {
            Accessible.id: objectName
            objectName: "panel.settingsView.reset"
            text: qsTr("Defaults")
            variant: KButton.Ghost

            onClicked: Models.DesktopSettings.resetTerminal()
        }
        KButton {
            variant: KButton.Ghost
            text: qsTr("Revert")
            visible: root.changed
            onClicked: root.revert()
        }
        KButton {
            Accessible.id: objectName
            objectName: "panel.settingsView.apply-terminal-settings"
            variant: KButton.Primary
            visible: root.changed
            text: qsTr("Apply")

            onClicked: Models.DesktopSettings.apply(root.fontFamily, size.value, root.cursorStyle, lineHeight.value / 100, scrollback.value, root.cursorBlink)
        }
    }
    ListGroup {
        Layout.fillWidth: true
        title: qsTr("Look")

        SwitchRow {
            title: qsTr("Keep terminals dark")
            identifier: "settings.keepTerminalsDark"
            on: Models.Appearance.keepsTerminalsDark
            onSwitched: wanted => Models.Appearance.setKeepsTerminalsDark(wanted)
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
                currentValue: Models.Appearance.summaryFirst
                onActivated: value => Models.Appearance.setSummaryFirst(value)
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
                Accessible.id: objectName
                objectName: "panel.settingsView.branchFolder.reset"
                compact: true
                text: qsTr("Beside the repository")
                variant: KButton.Ghost
                visible: Models.DesktopSettings.branchFolder.length > 0

                onClicked: Models.DesktopSettings.setBranchFolder("")
            }
            KButton {
                Accessible.id: objectName
                objectName: "panel.settingsView.branchFolder"
                compact: true
                text: qsTr("Choose…")

                onClicked: Models.DesktopFiles.requestDirectory("branches", Models.DesktopSettings.branchFolder || Models.DesktopSettings.effectiveWorkingDirectory)
            }
        }
    }
    Connections {
        function onDirectoryPicked(purpose: string, path: string) {
            if (purpose === "branches")
                Models.DesktopSettings.setBranchFolder(path);
        }

        target: Models.DesktopFiles
    }
}
