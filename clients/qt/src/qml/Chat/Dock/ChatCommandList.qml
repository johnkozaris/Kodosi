pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import QtQuick.Layouts

/// The commands of the agent that fit what the person typed after a slash.
Item {
    id: root

    required property var commands
    required property string draft
    required property Look look
    /// The person closed the list, until the next letter.
    property bool closed: false
    readonly property var found: {
        if (closed || draft[0] !== "/" || draft.length > 64 || /\s/.test(draft))
            return []
        const letters = draft.slice(1).toLowerCase()
        const starting = commands.filter(command => command.name.toLowerCase().startsWith(letters))
        if (letters.length === 0)
            return starting
        const rest = commands.filter(command => !command.name.toLowerCase().startsWith(letters))
        return starting.filter(command => command.name.toLowerCase() === letters).concat(
            starting.filter(command => command.name.toLowerCase() !== letters),
            rest.filter(command => command.name.toLowerCase().includes(letters)),
            rest.filter(command => !command.name.toLowerCase().includes(letters)
                && command.description.toLowerCase().includes(letters)))
    }
    /// The name of the command that the person went to with the keys or the pointer.
    property string pickedName: ""
    /// Until then the first one is meant, unless only its description has what the person typed.
    readonly property int picked: {
        const at = found.findIndex(command => command.name === pickedName)
        const isMeant = found[0]?.name.toLowerCase().includes(draft.slice(1).toLowerCase()) ?? false
        return at < 0 && isMeant ? 0 : at
    }
    readonly property var current: found[picked] ?? null
    readonly property real rowHeight: KodosiTheme.scaled(44)

    signal chosen(command: var)

    function move(step: int): bool {
        if (found.length === 0)
            return false
        const from = picked < 0 && step < 0 ? 0 : picked
        pickedName = found[(from + step + found.length) % found.length].name
        return true
    }

    function dismiss(): bool {
        if (found.length === 0)
            return false
        closed = true
        return true
    }

    onDraftChanged: {
        pickedName = ""
        closed = false
    }

    Layout.fillWidth: true
    Layout.fillHeight: true
    Layout.minimumHeight: Math.min(implicitHeight, rowHeight + 8)
    implicitHeight: Math.min(list.contentHeight, rowHeight * 6.5) + 8
    Accessible.role: Accessible.List
    Accessible.name: qsTr("Commands")

    Raised {
        anchors.fill: parent
        radius: KodosiTheme.radiusLg
        look: root.look
        fill: root.look.raised
    }
    SuggestionList {
        id: list

        anchors.fill: parent
        anchors.margins: 4
        model: root.found
        highlighted: root.picked

        delegate: KKey {
            id: row

            required property var modelData
            required property int index
            /// For the name and what it takes, beside the sign of a command that needs the terminal.
            readonly property real wordsRoom: (width - 20) * (modelData.terminal ? 0.6 : 1)

            width: ListView.view.width
            implicitHeight: detail.visible ? root.rowHeight : KodosiTheme.scaled(30)
            focusPolicy: Qt.NoFocus
            Accessible.name: "/" + modelData.name
            Accessible.description: [modelData.hint, modelData.origin, modelData.description,
                modelData.terminal ? qsTr("Command needs terminal view") : ""].filter(Boolean).join(" · ")
            onHoveredChanged: {
                if (hovered)
                    root.pickedName = modelData.name
            }
            onClicked: root.chosen(modelData)

            background: SelectionPill {
                visible: row.ListView.isCurrentItem
                look: root.look
            }
            contentItem: Item {
                Column {
                    x: 10
                    width: parent.width - 20
                    anchors.verticalCenter: parent.verticalCenter
                    spacing: 1

                    Row {
                        width: parent.width
                        spacing: 8

                        Footnote {
                            id: words

                            width: Math.min(implicitWidth, row.wordsRoom)
                            text: "/" + row.modelData.name
                            color: root.look.ink
                            font.family: "monospace"
                        }
                        Footnote {
                            id: hint

                            visible: text.length > 0
                            width: Math.min(implicitWidth, Math.max(0, row.wordsRoom - words.width - 8))
                            text: row.modelData.hint || ""
                            color: root.look.inkFaint
                            font.family: "monospace"
                        }
                        Rectangle {
                            anchors.verticalCenter: words.verticalCenter
                            visible: row.modelData.terminal === true
                            width: Math.min(needsTerminal.implicitWidth + 16,
                                Math.max(0, parent.width - words.width - 8 - (hint.visible ? hint.width + 8 : 0)))
                            height: KodosiTheme.scaled(20)
                            radius: height / 2
                            color: root.look.accentSoft
                            clip: true

                            Row {
                                id: needsTerminal

                                anchors.centerIn: parent
                                spacing: 4

                                KIcon {
                                    anchors.verticalCenter: parent.verticalCenter
                                    size: KodosiTheme.scaled(10)
                                    name: "terminal"
                                    color: root.look.accentStrong
                                }
                                Caption {
                                    anchors.verticalCenter: parent.verticalCenter
                                    text: qsTr("Command needs terminal view")
                                    color: root.look.accentStrong
                                    font.weight: Font.Medium
                                }
                            }
                        }
                    }
                    Caption {
                        id: detail

                        width: parent.width
                        visible: text.length > 0
                        text: [row.modelData.origin, row.modelData.description].filter(Boolean).join("  ")
                        color: root.look.inkMuted
                    }
                }
            }
        }
    }
}
