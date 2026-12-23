import KodosiBridge
import SwiftUI

public struct MachineAgentsSection: View {
    @Environment(\.theme) private var theme
    public let launcher: LauncherState
    private let runInSession: (String) -> Void

    public init(launcher: LauncherState, runInSession: @escaping (String) -> Void) {
        self.launcher = launcher
        self.runInSession = runInSession
    }

    /// Those that are here or coming, then the others.
    private var agents: [AgentInfo] {
        let all = launcher.agents ?? []
        let here = { (info: AgentInfo) in info.installed || info.setsUp }
        return all.filter(here) + all.filter { !here($0) }
    }

    public var body: some View {
        let agents = agents
        if !agents.isEmpty {
            VStack(alignment: .leading, spacing: 8) {
                header
                ListGroup {
                    ForEach(agents) { info in
                        row(info)
                    }
                }
                ForEach(agents) { info in
                    if let task = info.task, let failure = task.failure {
                        HStack(alignment: .center, spacing: 10) {
                            ErrorNote(message: failure.message)
                            Button {
                                if let command = failure.command {
                                    runInSession(command)
                                } else {
                                    launcher.setUp(info.agent, task.kind)
                                }
                            } label: {
                                if failure.command == nil {
                                    Text("Try again", bundle: .module)
                                } else {
                                    Text("Run in a session", bundle: .module)
                                }
                            }
                            .buttonStyle(.kodosi(.secondary, size: .small))
                            .fixedSize()
                            .accessibilityIdentifier("machines.agent.\(info.agent).retry")
                        }
                        .transition(AnyTransition.rise)
                    }
                }
            }
            .animation(theme.motion.fade, value: agents)
            .animation(theme.motion.fade, value: launcher.checkingUpdates)
        }
    }

    private var header: some View {
        HStack(spacing: 8) {
            Text("Agents", bundle: .module)
                .appTextStyle(.subhead)
                .foregroundStyle(theme.colors.inkMuted)
                .padding(.leading, 4)
            Spacer(minLength: 8)
            if launcher.checkingUpdates {
                ProgressCaption(text: String(localized: "Checking…", bundle: .module))
                    .accessibilityIdentifier("machines.agents.checking")
            } else {
                Button {
                    launcher.checkUpdates()
                } label: {
                    Text("Check for updates", bundle: .module)
                }
                .buttonStyle(.kodosi(.ghost, size: .small))
                .accessibilityIdentifier("machines.agents.checkUpdates")
            }
            let updatable = agents.filter(\.takesUpdate)
            if updatable.count > 1 {
                Button {
                    updatable.forEach { launcher.setUp($0.agent, .update) }
                } label: {
                    Text("Update all", bundle: .module)
                }
                .buttonStyle(.kodosi(.primary, size: .small))
                .accessibilityIdentifier("machines.agents.updateAll")
            }
        }
        .frame(minHeight: 26)
    }

    private func row(_ info: AgentInfo) -> some View {
        let activity: AgentMark.Activity = info.setsUp ? .working : info.installed ? .awake : .asleep
        let subtitle = subtitle(of: info)
        return ListRow(
            title: info.kind.label,
            subtitle: subtitle,
            monoSubtitle: info.installed && subtitle != nil,
            titleColor: (info.installed || info.setsUp) ? nil : theme.colors.inkMuted,
            leading: {
                AgentMark(kind: info.kind, size: 28, activity: activity)
            },
            trailing: {
                control(of: info)
            },
        )
        .frame(minHeight: 56)
        .accessibilityIdentifier("machines.agent.\(info.agent)")
    }

    private func subtitle(of info: AgentInfo) -> String? {
        guard info.installed else { return info.setsUp ? nil : String(localized: "Not installed", bundle: .module) }
        if info.update?.updateAvailable == true, let installed = info.update?.installedVersion, let latest = info.update?.latestVersion {
            return "\(installed) → \(latest)"
        }
        return info.update?.installedVersion
    }

    @ContentBuilder
    private func control(of info: AgentInfo) -> some View {
        if info.setsUp, info.task?.kind == .update {
            ProgressCaption(text: String(localized: "Updating…", bundle: .module))
                .accessibilityIdentifier("machines.agent.\(info.agent).busy")
        } else if !info.installed {
            AgentInstallKey(launcher: launcher, agent: info, identifier: "machines.agent.\(info.agent)")
        } else if let update = info.update {
            if !update.updateAvailable, update.installedVersion != nil, update.latestVersion != nil {
                StatusSign(form: .done)
                    .accessibilityLabel(Text("Up to date", bundle: .module))
                    .accessibilityIdentifier("machines.agent.\(info.agent).upToDate")
            } else if update.canUpdate {
                Button {
                    launcher.setUp(info.agent, .update)
                } label: {
                    Text("Update", bundle: .module)
                }
                .buttonStyle(.kodosi(.secondary, size: .small))
                .accessibilityIdentifier("machines.agent.\(info.agent).update")
            }
        }
    }
}

/// Installs an agent on a computer, and says so while it does. Machines and Dosi's settings share it.
public struct AgentInstallKey: View {
    let launcher: LauncherState
    let agent: AgentInfo
    let identifier: String

    public init(launcher: LauncherState, agent: AgentInfo, identifier: String) {
        self.launcher = launcher
        self.agent = agent
        self.identifier = identifier
    }

    public var body: some View {
        if agent.setsUp {
            ProgressCaption(text: String(localized: "Installing…", bundle: .module))
                .accessibilityIdentifier("\(identifier).busy")
        } else {
            Button {
                launcher.setUp(agent.agent, .install)
            } label: {
                Text("Install", bundle: .module)
            }
            .buttonStyle(.kodosi(.secondary, size: .small))
            .accessibilityIdentifier("\(identifier).install")
        }
    }
}
