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
