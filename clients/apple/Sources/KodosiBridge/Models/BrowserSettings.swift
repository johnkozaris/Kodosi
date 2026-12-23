import Foundation

public struct BrowserPrivacy: Codable, Equatable, Sendable {
    public var formPredictions: Bool
    public var crossSiteCookies: Bool
    public var adblock: Bool
    public var excludedHosts: [String]
}

public struct BrowserStatus: Decodable, Equatable, Sendable {
    public struct Source: Decodable, Hashable, Sendable {
        public let name: String
        public let browser: String
        public let protected: Bool
    }

    public let sources: [Source]
    public let sites: Int
    public let engine: String?
    /// How much of the engine is here while it downloads, in percent.
    public let getting: Int?
    public let privacy: BrowserPrivacy

    private enum Key: String, CodingKey { case sources, sites, engine, getting }

    public init(from decoder: any Decoder) throws {
        let fields = try decoder.container(keyedBy: Key.self)
        sources = try fields(.sources)
        sites = try fields(.sites)
        engine = try fields.ifPresent(.engine)
        getting = try fields.ifPresent(.getting)
        privacy = try BrowserPrivacy(from: decoder)
    }
}

public enum SignInScope: Sendable {
    case site(String)
    case all
}

/// The shared browser's settings on this computer: its engine, its privacy choices and the sign-ins copied into it.
public extension CommandSink {
    func browserStatus() async throws -> BrowserStatus {
        try await request("browser.status").decoded()
    }

    func setBrowserPrivacy(_ privacy: BrowserPrivacy) async throws {
        _ = try await request("browser.set", ["formPredictions": .bool(privacy.formPredictions),
                                              "crossSiteCookies": .bool(privacy.crossSiteCookies),
                                              "adblock": .bool(privacy.adblock),
                                              "excludedHosts": .strings(privacy.excludedHosts)])
    }

    func getBrowser() async throws {
        _ = try await request("browser.get")
    }

    func copySignIns(from source: String, scope: SignInScope) async throws -> Int {
        let selection: JSONValue = switch scope {
        case let .site(domain): ["site": .string(domain)]
        case .all: "all"
        }
        return try await request("browser.copy", ["name": .string(source), "scope": selection]).value("sites")
    }

    func removeCopiedSignIns() async throws -> Int {
        try await request("browser.forget").value("sites")
    }

    func removeBrowsingData() async throws {
        _ = try await request("browser.clear")
    }
}
