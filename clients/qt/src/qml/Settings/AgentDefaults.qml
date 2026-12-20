pragma ComponentBehavior: Bound
import Kodosi 1.0
import QtQuick
import QtQuick.Layouts
import Kodosi.Models 1.0 as Models

ListGroup {
    id: root

    property var info: null
    readonly property string agent: info ? info.agent : ""
    readonly property string agentLabel: Models.DesktopSettings.agentLabel(agent)
    readonly property var plan: agent.length > 0 ? Models.Launcher.plans[agent] || null : null
    readonly property var account: plan ? plan.account || null : null
    readonly property var modelSet: agent.length > 0 ? Models.Launcher.models[agent] : undefined
    readonly property bool loadingModels: agent.length > 0 && Models.Launcher.loadingModels.indexOf(agent) >= 0
    readonly property bool listsModels: !modelSet || modelSet.models.length > 0
    readonly property string modelId: plan ? plan.modelId : ""
    readonly property string modelTitle: plan && plan.model ? plan.model.label : modelId.length > 0 ? modelId : qsTr("Default")
    readonly property var efforts: plan ? plan.efforts : []
    readonly property string effortId: plan ? plan.effortId : ""
    readonly property int effortLevel: efforts.findIndex(entry => entry.id === effortId)
    readonly property var contexts: plan ? plan.contexts : []
    readonly property string contextId: plan ? plan.contextId : ""
    readonly property string contextLabel: (contexts.find(entry => entry.id === contextId) || {}).label || ""
    readonly property bool fast: plan ? plan.fast : false
    readonly property bool chat: plan ? plan.chat === true : false
    readonly property string permissions: plan ? plan.permissions : ""
    readonly property string output: plan ? plan.output : ""

    function loadModels(): void {
        if (visible && agent.length > 0)
            Models.Launcher.loadModels(agent)
    }

    footer: qsTr("New sessions start with these. What you choose in the launcher changes them too.")
    onVisibleChanged: loadModels()
    onAgentChanged: loadModels()

    component ModeRow: ListRow {
        id: mode

        property var options: []
        property string current: ""
        property string identifier: ""

        signal picked(string value)

        wholeSubtitle: true
        Accessible.role: Accessible.Grouping
        Accessible.name: title

        SegmentedPill {
            compact: true
            identifier: mode.identifier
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
        subtitle: root.account ? root.account.identity || qsTr("Signs in when it starts") : ""
        leading: AccountMark {
            size: 26
            initial: accountPicker.text.charAt(0)
            key: root.account ? root.account.folder || root.account.command : ""
            signedIn: !!root.account && !!root.account.identity
            tint: root.info && root.account
                ? Identity.accountTint(root.agent, root.info.accounts.findIndex(entry => entry.name === root.account.name))
                : Identity.kindTint(root.agent)
        }

        KPicker {
            id: accountPicker

            objectName: "settings.agents.account"
            Accessible.name: qsTr("Account")
            values: (root.info ? root.info.accounts : []).map(entry => ({ value: entry.name,
                label: Models.Launcher.accountTitle(entry.name, root.info.program) }))
            current: root.account ? root.account.name : ""
            onPicked: value => Models.Launcher.choose("account", root.agent, value)
        }
    }
    ListRow {
        visible: root.listsModels || root.efforts.length > 0
        title: qsTr("Model")

        EffortBars {
            visible: root.effortLevel >= 0
            level: root.effortLevel
            count: root.efforts.length
            barHeight: 10
        }
        PlainLabel {
            visible: root.contextLabel.length > 0
            text: root.contextLabel
            color: KodosiTheme.inkMuted
            font.pixelSize: KodosiTheme.fontFootnote
        }
        KButton {
            id: modelButton

            compact: true
            iconName: "chevron-down"
            iconTrailing: true
            working: !root.modelSet && root.loadingModels
            text: root.modelTitle
            objectName: "settings.agents.model"
            Accessible.id: objectName
            Accessible.name: qsTr("Model and effort")
            Accessible.description: (root.effortLevel >= 0 ? [Models.DesktopSettings.effortLabel(root.effortId)] : [])
                .concat(root.contextLabel.length > 0 ? [root.contextLabel] : []).join(", ")
            onClicked: {
                if (modelPopover.visible) {
                    modelPopover.close()
                } else {
                    Models.Launcher.loadModels(root.agent, true)
                    modelPopover.open()
                }
            }

            LauncherDropdown {
                id: modelPopover

                x: modelButton.width - width
                onOpened: modelList.reset()
                contentItem: Column {
                    width: 310

                    PickerList {
                        id: modelList

                        rows: AgentOptions.modelRows(root.modelSet, root.modelId, root.loadingModels, root.agentLabel)
                        listWidth: 310
                        objectName: "settings.agents.list.model"
                        Accessible.id: objectName
                        onPicked: id => {
                            Models.Launcher.choose("model", root.agent, id === "menu.default" ? "" : id)
                            modelPopover.close()
                        }
                        onClosed: modelPopover.close()
                    }
                    Rectangle {
                        visible: root.efforts.length > 0
                        width: parent.width
                        height: 1
                        color: KodosiTheme.alpha(KodosiTheme.hairline, 0.6)
                    }
                    EffortMeter {
                        visible: root.efforts.length > 0
                        width: parent.width
                        options: root.efforts.map(entry => ({ id: entry.id, label: Models.DesktopSettings.effortLabel(entry.id) }))
                        current: root.effortId
                        objectName: "settings.agents.effort"
                        Accessible.id: objectName
                        onPicked: effort => {
                            Models.Launcher.choose("effort", root.agent, effort)
                            modelPopover.close()
                        }
                    }
                    Rectangle {
                        visible: root.contexts.length > 0
                        width: parent.width
                        height: 1
                        color: KodosiTheme.alpha(KodosiTheme.hairline, 0.6)
                    }
                    ContextMeter {
                        visible: root.contexts.length > 0
                        width: parent.width
                        options: root.contexts
                        current: root.contextId
                        objectName: "settings.agents.context"
                        Accessible.id: objectName
                        onPicked: context => {
                            Models.Launcher.choose("context", root.agent, context)
                            modelPopover.close()
                        }
                    }
                }
            }
        }
    }
    SwitchRow {
        visible: root.info !== null && root.info.fast === true
        title: qsTr("Fast mode")
        subtitle: qsTr("Answers faster and costs more.")
        identifier: "settings.agents.fast"
        on: root.fast
        onSwitched: wanted => Models.Launcher.choose("fast", root.agent, wanted)
    }
    ModeRow {
        visible: root.info !== null && root.info.chat === true
        title: qsTr("Opens in")
        subtitle: Models.DesktopSettings.opening(root.info !== null && root.info.ownChat === true, root.chat)
        options: [{ value: "terminal", label: qsTr("Terminal") }, { value: "chat", label: qsTr("Chat") }]
        current: root.chat ? "chat" : "terminal"
        identifier: "settings.agents.view"
        onPicked: value => Models.Launcher.choose("chat", root.agent, value === "chat")
    }
    ModeRow {
        visible: root.info !== null && (root.info.permissions || []).length > 1
        title: qsTr("Permissions")
        subtitle: AgentOptions.permissionDetail(root.agent, root.permissions)
        options: (root.info ? root.info.permissions || [] : []).map(id => ({ value: id, label: AgentOptions.permissionLabel(id) }))
        current: root.permissions
        identifier: "settings.agents.permissions"
        onPicked: value => Models.Launcher.choose("permissions", root.agent, value)
    }
    ModeRow {
        visible: root.plan !== null && (root.plan.outputs || []).length > 0
        title: qsTr("Verbosity")
        subtitle: AgentOptions.outputDetail(root.output)
        options: (root.plan ? root.plan.outputs || [] : []).map(id => ({ value: id, label: AgentOptions.outputLabel(id) }))
        current: root.output
        identifier: "settings.agents.output"
        onPicked: value => Models.Launcher.choose("output", root.agent, value)
    }
}
