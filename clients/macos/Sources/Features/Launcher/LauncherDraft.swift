import Foundation
import KodosiBridge

struct LauncherRequest: Equatable {
    let id = UUID()
    var projectId: String?
}

struct LauncherDraft: Equatable {
    enum Target: Equatable {
        case local
        case remote(String)
    }

    var target: Target?
    var prompt = ""
    var command = ""
    var folder: String?
    var remoteFolders: [String: String] = [:]

    func computer(preferred: String?, online: [MyDeviceEntry]) -> String? {
        switch target {
        case .local: nil
        case let .remote(id): id
        case nil: preferred.flatMap { id in online.contains { $0.deviceId == id } ? id : nil }
        }
    }

    mutating func select(_ computer: String?) {
        target = computer.map(Target.remote) ?? .local
    }

    mutating func releaseEmptyTarget() {
        guard case let .remote(id) = target, prompt.isEmpty, command.isEmpty, remoteFolders[id] == nil else { return }
        target = nil
    }
}
