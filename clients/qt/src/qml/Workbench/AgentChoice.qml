import Kodosi 1.0
import QtQuick
import Kodosi.Models 1.0 as Models

/// What the next session of an agent starts with on one computer. Without an agent there is a plain terminal, and nothing to choose.
QtObject {

    required property var launcher
    required property string agent
    readonly property var info: launcher.agents.find(entry => entry.agent === agent) ?? null
    readonly property var plan: info ? launcher.plans[agent] ?? null : null
    readonly property var modelSet: info?.models ?? null
    readonly property bool installed: info?.installed ?? false
    readonly property string label: info ? Models.Agents.label(agent) : ""

    readonly property var account: plan?.account ?? null
    readonly property string accountTitle: account ? launcher.accountTitle(account.name, info.program) : ""
    readonly property string accountKey: account ? account.folder || account.command : ""
    readonly property color accountTint: account ? Identity.accountTint(agent, info.accounts.findIndex(entry => entry.name === account.name))
        : Identity.kindTint(agent)
    readonly property var usage: account ? usageOf(account) : null

    readonly property bool loadingModels: info?.modelsPending === true
    readonly property bool listsModels: !modelSet || modelSet.models.length > 0
    readonly property string modelId: plan?.modelId ?? ""
    readonly property string modelTitle: plan?.model?.label ?? modelId
    readonly property var modelRows: AgentOptions.modelRows(modelSet, modelId, loadingModels, label)
    readonly property var efforts: plan?.efforts ?? []
    readonly property int effortLevel: efforts.indexOf(plan?.effortId ?? "")
    readonly property string effortLabel: effortLevel >= 0 ? Models.Agents.effort(plan.effortId) : ""
    readonly property string contextLabel: plan?.contexts.find(entry => entry.id === plan.contextId)?.label ?? ""
    readonly property bool offersFast: info?.fast === true
    readonly property bool fast: plan?.fast ?? false

    readonly property bool offersChat: info?.chat === true
    readonly property bool chat: plan?.chat ?? false
    readonly property var permissionChoices: info?.permissions ?? []
    readonly property string permissions: plan?.permissions ?? ""
    readonly property var outputs: plan?.outputs ?? []
    readonly property string output: plan?.output ?? ""

    function pick(kind: string, value: var): void {
        launcher.choose(kind, agent, value)
    }
    function usageOf(entry: var): var {
        return entry.usage ? launcher.headline(entry.usage, modelId) ?? null : null
    }
}
