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
