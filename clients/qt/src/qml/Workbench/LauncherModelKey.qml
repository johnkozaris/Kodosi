pragma Translator: "AgentLauncher"

import Kodosi 1.0
import QtQuick
import QtQuick.Layouts

/// The model of the agent with its effort, its context and the fast mode.
PickerKey {
    id: root

    required property AgentChoice choice

    visible: choice.installed && (choice.listsModels || choice.efforts.length > 0 || choice.offersFast)
    title: choice.modelTitle || qsTr("Model")
    quiet: choice.modelTitle.length === 0
    loading: !choice.modelSet && choice.loadingModels
    Accessible.name: qsTr("Model and effort")
    Accessible.description: [title, choice.effortLabel, choice.contextLabel, choice.fast ? qsTr("Fast mode") : ""]
        .filter(part => part.length > 0).join(", ")
    glyph: KIcon { size: KodosiTheme.scaled(13); name: "agent"; color: Identity.kindTint(root.choice.agent) }
    accessoryShown: choice.effortLevel >= 0 || choice.contextLabel.length > 0 || choice.fast
    accessory: Row {
        spacing: 5

        EffortBars {
            anchors.verticalCenter: parent.verticalCenter
            visible: root.choice.effortLevel >= 0
            level: root.choice.effortLevel
            count: root.choice.efforts.length
            barHeight: 10
            lit: root.look.accent
            unlit: KodosiTheme.alpha(root.look.ink, 0.2)
        }
        Footnote {
            anchors.verticalCenter: parent.verticalCenter
            visible: text.length > 0
            text: root.choice.contextLabel
            color: root.look.inkMuted
            font.weight: Font.DemiBold
        }
        KIcon {
            anchors.verticalCenter: parent.verticalCenter
            visible: root.choice.fast
            size: KodosiTheme.scaled(11)
            name: "bolt"
            solid: true
            color: root.look.accent
        }
    }
    menu: LauncherDropdown {
        id: dropdown

        parent: root
        onAboutToShow: root.choice.launcher.loadModels(root.choice.agent, true)
        onOpened: models.reset()

        contentItem: Column {
            width: 310

            ModelChoices {
                id: models

                choice: root.choice
                onPicked: (kind, value) => {
                    root.choice.pick(kind, value)
                    dropdown.close()
                }
                onClosed: dropdown.close()
            }
            MenuDivider { visible: root.choice.offersFast }
            RowLayout {
                visible: root.choice.offersFast
                x: 14
                width: parent.width - 28
                height: Math.max(48, implicitHeight + 20)
                spacing: 10

                KIcon {
                    size: KodosiTheme.scaled(13)
                    name: "bolt"
                    solid: true
                    color: root.choice.fast ? KodosiTheme.accent : KodosiTheme.inkFaint
                }
                ColumnLayout {
                    Layout.fillWidth: true
                    spacing: 2

                    PlainLabel {
                        Layout.fillWidth: true
                        text: qsTr("Fast mode")
                        font.weight: Font.Medium
                    }
                    Footnote {
                        text: qsTr("Answers faster and costs more.")
                        wraps: true
                    }
                }
                KSwitch {
                    on: root.choice.fast
                    Accessible.name: qsTr("Fast mode")
                    Accessible.description: qsTr("Answers faster and costs more.")
                    onSwitched: wanted => root.choice.pick("fast", wanted)
                }
            }
        }
    }
}
