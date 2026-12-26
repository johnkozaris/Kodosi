pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts
import Kodosi.Models 1.0 as Models

/// The questions of an agent. Each has answers to choose from or a field.
ColumnLayout {
    id: root

    required property var ask
    required property Models.SessionChat chat
    required property var session
    required property Look look
    required property real room
    required property Flickable viewport
    readonly property var picked: chat.picks
    readonly property var questions: ask.questions || []
    readonly property bool markRequired: questions.some(entry => entry.optional)
    readonly property bool complete: questions.every((entry, index) => entry.optional || (picked[index] || []).some(value => String(value).trim().length > 0))

    function choose(option: int, index: int): void {
        if (ask.direct) {
            chat.answer(ask.version, { kind: "answers", answers: [[option]] })
            return
        }
        let chosen = (picked[index] || []).slice()
        if (questions[index].multiple) {
            const at = chosen.indexOf(option)
            if (at >= 0)
                chosen.splice(at, 1)
            else
                chosen.push(option)
        } else {
            chosen = questions[index].optional && chosen.includes(option) ? [] : [option]
        }
        chat.pick(ask.version, index, chosen)
    }
    function reveal(item: Item): void {
        topics.positionViewAtChild(item, Flickable.Contain)
        viewport.positionViewAtChild(item, Flickable.Contain)
    }

    spacing: 10

    AskHeader {
        chat: root.chat
        session: root.session
        look: root.look
        sign: "question"

        PlainLabel {
            Layout.fillWidth: true
            visible: text.length > 0
            text: root.ask.topics || ""
            color: root.look.ink
            font.weight: Font.DemiBold
        }
    }
    Flickable {
        id: topics

        Layout.fillWidth: true
        Layout.preferredHeight: Math.min(list.implicitHeight, Math.max(120, root.room - 110))
        contentHeight: list.implicitHeight
        boundsBehavior: Flickable.StopAtBounds
        clip: contentHeight > height
        ScrollBar.vertical: KScrollBar {}

        Column {
            id: list

            width: parent.width
            spacing: 14

            Repeater {
                model: root.questions

                Column {
                    id: asked

                    required property var modelData
                    required property int index
                    readonly property var chosen: root.picked[index] || []
                    readonly property string label: modelData.question + (root.markRequired && !modelData.optional ? " *" : "")

                    width: list.width
                    spacing: 8

                    KReadOnlyText {
                        width: parent.width
                        text: asked.label
                        look: root.look
                    }
                    Loader {
                        width: parent.width
                        active: !root.ask.direct && asked.modelData.options.length === 0
                        visible: active

                        sourceComponent: KTextField {
                            id: field

                            function stayInSight(): void {
                                if (activeFocus)
                                    root.reveal(field)
                            }

                            text: asked.chosen[0] || ""
                            Accessible.name: asked.label
                            onTextEdited: root.chat.pick(root.ask.version, asked.index, [text])
                            onActiveFocusChanged: stayInSight()

                            Connections {
                                target: root.viewport
                                enabled: field.activeFocus

                                function onHeightChanged(): void {
                                    Qt.callLater(field.stayInSight)
                                }
                                function onWidthChanged(): void {
                                    Qt.callLater(field.stayInSight)
                                }
                            }
                        }
                    }
                    AskOptions {
                        width: parent.width
                        visible: options.length > 0
                        options: asked.modelData.options
                        multiple: asked.modelData.multiple
                        chosen: asked.chosen
                        look: root.look
                        onPicked: option => root.choose(option, asked.index)
                        onReached: option => root.reveal(option)
                    }
                }
            }
        }
    }
    KButton {
        id: send

        visible: !root.ask.direct
        compact: true
        variant: KButton.Primary
        terminalLook: root.look
        text: qsTr("Send")
        enabled: root.complete
        onVisualFocusChanged: if (visualFocus) root.viewport.positionViewAtChild(send, Flickable.Contain)
        onClicked: root.chat.answer(root.ask.version, { kind: "answers", answers: root.questions.map((entry, index) => root.picked[index] || []) })
    }
}
