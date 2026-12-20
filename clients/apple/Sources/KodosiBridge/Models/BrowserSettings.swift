import Foundation

public struct BrowserStatus: Equatable, Sendable {
    public struct Source: Decodable, Hashable, Sendable {
        public let name: String
        public let browser: String
        public let protected: Bool

        public init(name: String, browser: String, protected: Bool) {
            self.name = name
            self.browser = browser
            self.protected = protected
        }
    }

    public let sources: [Source]
    public let sites: Int
    public let engine: String?
    public let getting: Int?
    public let formPredictions: Bool
    public let crossSiteCookies: Bool
    public let adblock: Bool
    public let excludedHosts: [String]

    public init(sources: [Source], sites: Int, engine: String?, getting: Int?, formPredictions: Bool,
                crossSiteCookies: Bool, adblock: Bool = true, excludedHosts: [String] = [])
    {
        self.sources = sources
        self.sites = sites
        self.engine = engine
        self.getting = getting
        self.formPredictions = formPredictions
        self.crossSiteCookies = crossSiteCookies
        self.adblock = adblock
        self.excludedHosts = excludedHosts
    }
}

public enum SignInScope: Sendable {
    case site(String)
    case all
}

/// The shared browser's settings on this computer: its engine, its privacy choices and the sign-ins copied into it.
public extension CommandSink {
    func browserStatus() async throws -> BrowserStatus {
        let event = try await request("browser.status", [:])
        return try BrowserStatus(sources: event.value("sources"), sites: event.value("sites"), engine: event.string("engine"),
                                 getting: try? event.value("getting", as: Int.self),
                                 formPredictions: event.value("formPredictions"), crossSiteCookies: event.value("crossSiteCookies"),
                                 adblock: event.value("adblock"), excludedHosts: event.value("excludedHosts"))
    }

    func setBrowserPrivacy(formPredictions: Bool, crossSiteCookies: Bool, adblock: Bool, excludedHosts: [String]) async throws {
        _ = try await request("browser.set", ["formPredictions": .bool(formPredictions),
                                              "crossSiteCookies": .bool(crossSiteCookies),
                                              "adblock": .bool(adblock),
                                              "excludedHosts": .array(excludedHosts.map(JSONValue.string))])
    }

    func getBrowser() async throws {
        _ = try await request("browser.get", [:])
    }

    func copySignIns(from source: String, scope: SignInScope) async throws -> Int {
        let selection: JSONValue = switch scope {
        case let .site(domain): .object(["site": .string(domain)])
        case .all: .string("all")
        }
        return try await request("browser.copy", ["name": .string(source), "scope": selection]).value("sites")
    }

    func removeCopiedSignIns() async throws -> Int {
        try await request("browser.forget", [:]).value("sites")
    }

    func removeBrowsingData() async throws {
        _ = try await request("browser.clear", [:])
    }
}
