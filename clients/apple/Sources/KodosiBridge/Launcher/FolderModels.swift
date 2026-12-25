import Foundation

public struct FolderList: Decodable, Equatable, Sendable {
    public let path: String
    public let parent: String?
    public let home: String
    public let folders: [String]
    public let recent: [String]

    public var separator: String {
        home.contains("\\") ? "\\" : "/"
    }

    public func shown(_ folder: String) -> String {
        if folder == home {
            return "~"
        }
        let prefix = home.hasSuffix(separator) ? home : home + separator
        return folder.hasPrefix(prefix) ? "~" + separator + folder.dropFirst(prefix.count) : folder
    }

    public func child(_ name: String) -> String {
        path.hasSuffix(separator) ? path + name : path + separator + name
    }

    public func name(of folder: String) -> String {
        folder == home ? String(localized: "Home", bundle: .module) : HostPath.folderName(folder)
    }
}

public struct RepositoryChoices: Decodable, Equatable, Sendable {
    public enum GitHub: String, Decodable, Sendable {
        case ready, signedOut, missing
    }

    public let github: GitHub
    public let repositories: [RepositoryChoice]
}

public struct RepositoryChoice: Decodable, Equatable, Identifiable, Sendable {
    public let name: String
    public let url: String
    public let folder: String?
    public let `private`: Bool

    public init(name: String, url: String, folder: String? = nil, private: Bool = false) {
        self.name = name
        self.url = url
        self.folder = folder
        self.private = `private`
    }

    public var id: String {
        url.lowercased()
    }
}
