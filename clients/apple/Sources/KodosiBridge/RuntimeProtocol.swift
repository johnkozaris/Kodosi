import Foundation
import KodosiKit

public struct RuntimeEvent: Decodable, Sendable {
    public let type: String
    public let accountUserId: String?
    public let accountEpoch: UInt64
    public let payload: [String: JSONValue]
    private let sessions: [RuntimeSession]?

    public init(from decoder: any Decoder) throws {
        let envelope = try decoder.container(keyedBy: CodingKeys.self)
        type = try envelope.decode(String.self, forKey: .type)
        guard !type.isEmpty else {
            throw DecodingError.dataCorruptedError(forKey: .type, in: envelope, debugDescription: "Invalid runtime event envelope")
        }
        accountEpoch = try envelope.decode(UInt64.self, forKey: .accountEpoch)
        accountUserId = try envelope.decode(String?.self, forKey: .accountUserId)
        if type == "sessions.snapshot" {
            sessions = try envelope.decode([RuntimeSession].self, forKey: .sessions)
            payload = [:]
        } else {
            sessions = nil
            payload = try decoder.singleValueContainer().decode([String: JSONValue].self)
        }
    }

    private enum CodingKeys: String, CodingKey { case type, accountUserId, accountEpoch, sessions }

    public func string(_ key: String) -> String? {
        payload[key]?.stringValue
    }

    public func bool(_ key: String) -> Bool? {
        payload[key]?.boolValue
    }

    public func uint(_ key: String) -> UInt64? {
        payload[key]?.uint64Value
    }

    public func value<T: Decodable>(_ key: String, as type: T.Type = T.self) throws -> T {
        if key == "sessions", let sessions, let value = sessions as? T {
            return value
        }
        guard let value = payload[key] else {
            throw RuntimeError.invalidResponse(String(localized: "Kodosi got an incomplete answer.", bundle: .module))
        }
        return try value.decode(as: type)
    }

    /// All its fields as one value.
    public func decoded<T: Decodable>(as type: T.Type = T.self) throws -> T {
        try JSONValue.object(payload).decode(as: type)
    }
}

public enum RuntimeError: LocalizedError, Equatable {
    case unavailable
    case rejected(Int32)
    case invalidResponse(String)
    case operation(String)
    case accountChanged
    /// The app missed events and gets everything anew, so it waits for no answer from before.
    case fellBehind
    /// The person said No themselves.
    case declined(String)
    case notSent(String)
    /// Kodosi asks again by itself.
    case refresh(String)
    /// The answer never came, so nobody knows if it worked.
    case timedOut(String)

    /// What the runtime says of a request that failed.
    init(_ event: RuntimeEvent) {
        let message = event.string("message") ?? String(localized: "That did not work.", bundle: .module)
        self = switch event.string("cause") {
        case "declined": .declined(message)
        case "notSent": .notSent(message)
        case "refresh": .refresh(message)
        case "timedOut": .timedOut(message)
        default: .operation(message)
        }
    }

    public var errorDescription: String? {
        switch self {
        case .unavailable: String(localized: "Kodosi is not ready.", bundle: .module)
        case let .rejected(code): Self.words(for: code) ?? String(localized: "That did not work.", bundle: .module)
        case let .invalidResponse(message), let .operation(message), let .declined(message), let .notSent(message), let .refresh(message),
             let .timedOut(message): message
        case .fellBehind: String(localized: "Kodosi cannot tell if that worked. Check before you try again.", bundle: .module)
        case .accountChanged: String(localized: "Your account changed before that finished.", bundle: .module)
        }
    }

    /// The person gave it up themselves, or Kodosi asks again by itself.
    static func isSilent(_ error: any Error) -> Bool {
        switch error {
        case is CancellationError, RuntimeError.declined, RuntimeError.refresh: true
        default: false
        }
    }

    /// The app stopped waiting, for another account or because it fell behind.
    public static func gaveUp(_ error: any Error) -> Bool {
        [.accountChanged, .fellBehind].contains(error as? RuntimeError)
    }

    public static func words(for code: Int32) -> String? {
        var words = [CChar](repeating: 0, count: Int(KODOSI_FAILURE_WORDS_BYTES))
        guard kodosi_failure_words(code, &words, UInt(words.count)) == 1 else { return nil }
        return String(decoding: words.prefix { $0 != 0 }.map { UInt8(bitPattern: $0) }, as: UTF8.self)
    }
}
