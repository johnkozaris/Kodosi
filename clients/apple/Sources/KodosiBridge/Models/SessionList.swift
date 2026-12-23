/// The sessions as the runtime lists them.
public struct SessionList: Decodable, Sendable {
    /// In the order of the list. The hidden and the closing ones come last.
    public let sessions: [RuntimeSession]
    /// The list as a person sees it.
    public let computers: [SessionComputer]
    /// No session is missing.
    public let complete: Bool
}

/// The sessions of one computer in the list. The runtime decides where each session stands.
public struct SessionComputer: Decodable, Equatable, Identifiable, Sendable {
    public struct Owner: Decodable, Equatable, Sendable {
        public let userId: String
        public let name: String
    }

    /// Nil for the computer that this app runs on, like its name and its title.
    public let deviceId: String?
    public let name: String?
    public let title: String?
    /// Whose it is, if it is not the person's own.
    public let owner: Owner?
    /// None of its sessions can be reached now.
    public let away: Bool
    public let canStart: Bool
    public fileprivate(set) var folders: [SessionFolder]

    public var id: String {
        deviceId ?? "local"
    }

    public var sessionIds: [String] {
        folders.flatMap(\.sessionIds)
    }
}

/// The sessions that work in one folder of a computer.
public struct SessionFolder: Decodable, Equatable, Identifiable, Sendable {
    public let id: String
    /// Nil for the sessions whose folder nobody knows.
    public let directory: String?
    public let name: String?
    public let repository: Bool
    /// The newest session here with an agent, for a new one like it.
    public let like: String?
    public fileprivate(set) var sessionIds: [String]
}

public extension [SessionComputer] {
    /// The list with only these sessions, and without the folders and computers that have none of them.
    func keeping(_ shown: (String) -> Bool) -> [SessionComputer] {
        compactMap { computer in
            var computer = computer
            computer.folders = computer.folders.compactMap { folder in
                var folder = folder
                folder.sessionIds = folder.sessionIds.filter(shown)
                return folder.sessionIds.isEmpty ? nil : folder
            }
            return computer.folders.isEmpty ? nil : computer
        }
    }

    /// The list with these folders of a computer, or these sessions of a folder, in this order.
    func arranged(_ ids: [String]) -> [SessionComputer] {
        map { computer in
            var computer = computer
            computer.folders = computer.folders.arranged(ids, by: \.id).map { folder in
                var folder = folder
                folder.sessionIds = folder.sessionIds.arranged(ids, by: \.self)
                return folder
            }
            return computer
        }
    }
}

private extension Array {
    func arranged(_ ids: [String], by id: (Element) -> String) -> [Element] {
        var moved = ids.compactMap { wanted in first { id($0) == wanted } }[...]
        return map { ids.contains(id($0)) ? moved.popFirst() ?? $0 : $0 }
    }
}
