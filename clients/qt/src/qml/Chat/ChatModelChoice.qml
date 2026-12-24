import Kodosi 1.0
import QtQml
import Kodosi.Models 1.0 as Models

/// What the agent of a session works with, and what someone can change while it runs.
QtObject {
    id: root

    required property var session
    readonly property string agent: session.program || ""
    readonly property var live: session.programLive || ({})
    readonly property var settings: session.programSettings || ({})
    readonly property var pending: session.programPending || ({})
    readonly property var launcher: session.kind === "local" ? Models.Launcher
        : session.isOwner === true && (session.hostDeviceId || "").length > 0
            ? Models.Launcher.of(session.hostDeviceId) : null
    readonly property var info: launcher ? launcher.agents.find(entry => entry.agent === agent) || ({}) : ({})
    readonly property bool changesModel: agent.length > 0 && (live.model === true || live.effort === true || live.context === true)
        && launcher !== null
    readonly property bool changesModes: agent.length > 0 && (live.permissions || []).length > 0
    /// There is something to change, and the person may.
    readonly property bool changes: session.canControl === true
        && (changesModel || changesModes || output.length > 0 || live.fast === true)

    readonly property var models: changesModel ? info.models ?? null : null
    readonly property string model: pending.model ?? settings.model ?? ""
    readonly property var modelEntry: (models ? models.models || [] : []).find(option => option.id === model) || ({})
    readonly property var modelOptions: (models ? models.models || [] : []).map(option => ({ id: option.id, label: option.label }))
    readonly property string modelHint: shownValue(modelLabel(model), pending.model !== undefined)

    readonly property string effort: pending.model !== undefined ? pending.effort ?? "" : pending.effort ?? settings.effort ?? ""
    readonly property var effortOptions: (models ? Models.Launcher.efforts(models, model) : [])
        .map(id => ({ id: id, label: Models.Agents.effort(id) }))
    readonly property string effortHint: shownValue(effort.length > 0 ? Models.Agents.effort(effort) : "",
        pending.effort !== undefined)

    readonly property string context: pending.model !== undefined ? pending.context ?? "" : pending.context ?? settings.context ?? ""
    readonly property var contextOptions: (modelEntry.contexts || []).map(option => ({ id: option.id, label: option.label,
        detail: option.costsMore === true ? qsTr("Costs more with this model.") : "" }))
    readonly property string contextHint: shownValue((contextOptions.find(option => option.id === context) || {}).label || "",
        pending.context !== undefined)

    readonly property bool fast: pending.fast ?? settings.fast ?? false
    readonly property string fastTitle: shownValue(qsTr("Fast mode"), pending.fast !== undefined)

    readonly property string permissions: pending.permissions ?? settings.permissions ?? ""
    readonly property var knownPermissions: changesModes ? info.permissions || [] : []
    readonly property var permissionOptions: ["ask", "auto", "unrestricted"]
        .filter(id => knownPermissions.includes(id) || (live.permissions || []).includes(id) || id === permissions)
        .map(id => ({ id: id, label: AgentOptions.permissionLabel(id), enabled: (live.permissions || []).includes(id),
            detail: (live.permissions || []).includes(id) ? "" : qsTr("Only at start") }))
    readonly property string permissionsHint: shownValue(AgentOptions.permissionLabel(permissions), pending.permissions !== undefined)

    readonly property string output: settings.output ?? ""
    readonly property var knownOutputs: output.length > 0 ? info.outputs || [] : []
    readonly property var outputOptions: ["quiet", "standard", "detailed"]
        .filter(id => knownOutputs.includes(id) || id === output)
        .map(id => ({ id: id, label: AgentOptions.outputLabel(id), enabled: false, detail: id === output ? "" : qsTr("Only at start") }))
    readonly property string outputHint: AgentOptions.outputLabel(output)

    /// When a change counts, and whether the agent keeps it.
    readonly property string keepingNote: note(live.keeps === true)
    readonly property string turnNote: note(false)

    function modelLabel(id: string): string {
        if (id.length === 0)
            return qsTr("Default")
        return ((models ? models.models || [] : []).find(option => option.id === id) || { label: id }).label
    }
    function shownValue(value: string, waits: bool): string {
        return waits ? qsTr("%1, after this turn").arg(value) : value
    }
    function note(keeps: bool): string {
        if (!changes)
            return ""
        const label = Models.Agents.label(agent)
        const busy = session.working === true || session.waiting === "blocked"
        return [busy ? qsTr("%1 changes when it finishes its turn.").arg(label) : "",
            keeps ? qsTr("%1 also keeps the model, effort and fast mode the next time it starts.").arg(label) : ""]
            .filter(text => text.length > 0).join(" ")
    }
}
