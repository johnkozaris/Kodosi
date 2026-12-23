import Foundation
import KodosiApp
import KodosiBridge
import KodosiDesign

/// What the lists of the launcher and of the settings show.
extension PickerRow {
    @MainActor
    static func projects(_ deps: AppDependencies, current: String?, pick: @escaping (String?) -> Void) -> [PickerRow] {
        let userId = deps.projects.userId
        return deps.projects.entries.map { entry in
            let others = (deps.projects.details[entry.id]?.members ?? []).filter { $0.userId != userId }
            let subtitle: String? = if !others.isEmpty {
                String(localized: "Shared with \(others.map(\.personName).formatted(.list(type: .and)))")
            } else if let userId, entry.ownerUserId != userId {
                String(localized: "Shared")
            } else {
                nil
            }
            return PickerRow(id: entry.id, title: entry.name, subtitle: subtitle, icon: .project(entry.id), current: entry.id == current) {
                pick(entry.id)
            }
        } + (current == nil ? [] : [
            PickerRow(id: "menu.project.remove", title: String(localized: "Remove from project"), icon: .slot(.close), adds: true) { pick(nil) },
        ])
    }

    /// The computers that a session can start on, and those that can be woken for it.
    @MainActor
    static func computers(_ deps: AppDependencies, current: NewSession.Place?, pick: @escaping (NewSession.Place) -> Void) -> [PickerRow] {
        func row(_ place: NewSession.Place, _ title: String, _ system: ComputerPower.System?) -> PickerRow {
            PickerRow(id: place.computer ?? "menu.here", title: title, icon: .device(system), current: current == place) { pick(place) }
        }
        let labels = deps.deviceLabels
        return [row(.here, String(localized: "This Mac"), .mac)]
            + deps.account.computers.map { row(.computer($0.deviceId), labels.device($0), deps.power.computers[$0.deviceId]?.system) }
            + deps.power.asleep(among: deps.account.devices).map { device in
                let power = deps.power.computers[device.deviceId]
                let waking = power?.busy == .waking
                let name = labels.device(device)
                return PickerRow(
                    id: "menu.wake.\(device.deviceId)", title: waking ? String(localized: "Waking \(name)…") : String(localized: "Wake \(name)"),
                    icon: .device(power?.system), adds: true, pick: waking ? nil : { deps.power.wake(device.deviceId) },
                )
            }
    }

    static func accounts(of info: AgentInfo, plan: LaunchPlan? = nil, current: String? = nil, pick: @escaping (String) -> Void) -> [PickerRow] {
        info.accounts.enumerated().map { place, account in
            let title = account.title(program: info.program)
            return PickerRow(
                id: account.name, title: title, subtitle: account.identity ?? String(localized: "Signs in when it starts"),
                icon: .account(initial: String(title.prefix(1)), key: account.signIn, signedIn: account.identity != nil, tint: info.kind.tint(account: place)),
                usage: plan?.usage(of: account), loadsUsage: plan?.loadsUsage(of: account) == true,
                current: account.name == plan?.account?.name ?? current,
            ) { pick(account.name) }
        }
    }

    static func folders(_ folders: [String], places: FolderList?, current: String?, pick: @escaping (String) -> Void) -> [PickerRow] {
        folders.map { path in
            PickerRow(
                id: path, title: places?.name(of: path) ?? HostPath.folderName(path),
                subtitle: places?.shown(path) ?? tilde(path), icon: .folder, current: path == current,
            ) { pick(path) }
        }
    }
}

func tilde(_ path: String) -> String {
    let home = ProcessInfo.processInfo.environment["HOME"] ?? FileManager.default.homeDirectoryForCurrentUser.path
    return path == home ? "~" : path.hasPrefix(home + "/") ? "~" + path.dropFirst(home.count) : path
}
