pragma ComponentBehavior: Bound
import Kodosi 1.0
import QtQuick
import Kodosi.Models 1.0 as Models

ListGroup {
    id: root

    property var info: null
    readonly property AgentChoice choice: AgentChoice {
        launcher: Models.Launcher
        agent: root.info?.agent ?? ""
    }

    footer: qsTr("New sessions start with these. What you choose in the launcher changes them too.")

    Models.AgentsLook {
        launcher: Models.Launcher
        models: root.choice.agent
        active: root.visible
    }

    component ModeRow: ListRow {
        id: mode

        property var options: []
        property string current: ""

        signal picked(string value)

        wholeSubtitle: true
        Accessible.role: Accessible.Grouping
        Accessible.name: title

        SegmentedPill {
            compact: true
            options: mode.options
            currentValue: mode.current
            onActivated: value => {
                if (value !== mode.current)
                    mode.picked(value)
            }
        }
    }

    ListRow {
        visible: root.info !== null && root.info.accounts.length > 1
        title: qsTr("Account")
        subtitle: root.choice.account ? root.choice.account.identity || qsTr("Signs in when it starts") : ""
        leading: AccountMark {
            size: 26
            initial: accountPicker.text.charAt(0)
            key: root.choice.accountKey
            signedIn: !!root.choice.account?.identity
            tint: root.choice.accountTint
        }

        KPicker {
            id: accountPicker

            Accessible.name: qsTr("Account")
            values: (root.info?.accounts ?? []).map(entry => ({ value: entry.name,
                label: entry.title }))
            current: root.choice.account?.name ?? ""
            onPicked: value => root.choice.pick("account", value)
        }
    }
    ListRow {
        visible: root.choice.listsModels || root.choice.efforts.length > 0
        iconName: "chip"
        tint: KodosiTheme.tilePurple
        title: qsTr("Model")

        EffortBars {
            visible: root.choice.effortLevel >= 0
            level: root.choice.effortLevel
            count: root.choice.efforts.length
        }
        Footnote {
            visible: text.length > 0
            text: root.choice.contextLabel
        }
        KButton {
            compact: true
            iconName: "chevron-down"
            iconTrailing: true
            working: root.choice.loadingModels
            text: root.choice.modelTitle || qsTr("Default")
            Accessible.name: qsTr("Model and effort")
            Accessible.description: [root.choice.effortLabel, root.choice.contextLabel].filter(part => part.length > 0).join(", ")
            onClicked: modelMenu.toggle()

            KeyPopup {
                id: modelMenu
                trailing: true
                gap: 6
                sourceComponent: LauncherDropdown {
                    onAboutToShow: Models.Launcher.askModels(root.choice.agent)
                    onOpened: models.reset()

                    contentItem: ModelChoices {
                        id: models

                        choice: root.choice
                        onPicked: (kind, value) => {
                            root.choice.pick(kind, value)
                            modelMenu.close()
                        }
                        onClosed: modelMenu.close()
                    }
                }
            }
        }
    }
    SwitchRow {
        visible: root.choice.offersFast
        iconName: "bolt"
        tint: KodosiTheme.tileOrange
        title: qsTr("Fast mode")
        subtitle: qsTr("Answers faster and costs more.")
        on: root.choice.fast
        onSwitched: wanted => root.choice.pick("fast", wanted)
    }
    ModeRow {
        visible: root.choice.offersChat
        iconName: "chat"
        tint: KodosiTheme.tileBlue
        title: qsTr("Opens in")
        subtitle: Models.Agents.opening(root.info?.ownChat === true, root.choice.chat)
        options: [{ value: "terminal", label: qsTr("Terminal") }, { value: "chat", label: qsTr("Chat") }]
        current: root.choice.chat ? "chat" : "terminal"
        onPicked: value => root.choice.pick("chat", value === "chat")
    }
    ModeRow {
        visible: root.choice.permissionChoices.length > 1
        iconName: "shield-lock"
        tint: KodosiTheme.tileAmber
        title: qsTr("Permissions")
        subtitle: AgentOptions.permissionDetail(root.choice.agent, root.choice.permissions)
        options: root.choice.permissionChoices.map(id => ({ value: id, label: AgentOptions.permissionLabel(id) }))
        current: root.choice.permissions
        onPicked: value => root.choice.pick("permissions", value)
    }
    ModeRow {
        visible: root.choice.outputs.length > 0
        iconName: "align"
        tint: KodosiTheme.tileTeal
        title: qsTr("Verbosity")
        subtitle: AgentOptions.outputDetail(root.choice.output)
        options: root.choice.outputs.map(id => ({ value: id, label: AgentOptions.outputLabel(id) }))
        current: root.choice.output
        onPicked: value => root.choice.pick("output", value)
    }
}
