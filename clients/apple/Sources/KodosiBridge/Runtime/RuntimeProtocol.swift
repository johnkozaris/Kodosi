import Foundation
import KodosiKit

/// News from the runtime. Whoever needs something of it reads that in the type that it has.
public struct RuntimeEvent: DecodableWithConfiguration, Sendable {
    /// What comes many times a second, or can be large. It is read beside the main thread.
    public enum Frequent: Sendable {
        case sessions(SessionList)
        case dosi(DosiItem)
        case part(DocumentPart)
        case notes(String)
    }

    public let type: String
    public let accountUserId: String?
    public let accountEpoch: UInt64
    public let frequent: Frequent?
    /// The command that it answers.
    let requestId: String?
    let operation: String?
    private let bytes: Data

    public init(_ bytes: Data) throws {
        self = try JSONDecoder().decode(Self.self, from: bytes, configuration: bytes)
    }

    public init(from decoder: any Decoder, configuration bytes: Data) throws {
        self.bytes = bytes
        let fields = try decoder.container(keyedBy: Key.self)
        type = try fields.decode(String.self, forKey: "type")
        guard !type.isEmpty else {
            throw DecodingError.dataCorruptedError(forKey: "type", in: fields, debugDescription: "An event has a type")
        }
        accountEpoch = try fields.decode(UInt64.self, forKey: "accountEpoch")
        accountUserId = try fields.decode(String?.self, forKey: "accountUserId")
        requestId = try fields.decodeIfPresent(String.self, forKey: "requestId")
        operation = try fields.decodeIfPresent(String.self, forKey: "operation")
        frequent = switch type {
        case "sessions.snapshot": try .sessions(SessionList(from: decoder))
        case "dosi.item": try .dosi(fields.decode(DosiItem.self, forKey: "item"))
        case "document.frame": try .part(DocumentPart(from: decoder))
        case "notes.frame": try .notes(fields.decode(String.self, forKey: "frame"))
        default: nil
        }
    }

    public func string(_ key: String) -> String? {
        try? value(key)
    }

    public func bool(_ key: String) -> Bool? {
        try? value(key)
    }

    public func value<T: Decodable>(_ key: String, as _: T.Type = T.self) throws -> T {
        do {
            return try JSONDecoder().decode(Field<T>.self, from: bytes, configuration: Key(key)).value
        } catch let DecodingError.keyNotFound(missing, _) where missing is Key {
            throw RuntimeError.invalidResponse(String(localized: "Kodosi got an incomplete answer.", bundle: .module))
        }
    }

    /// All its fields as one value.
    public func decoded<T: Decodable>(as type: T.Type = T.self) throws -> T {
        try JSONDecoder().decode(type, from: bytes)
    }

    private struct Field<T: Decodable>: DecodableWithConfiguration {
        let value: T

        init(from decoder: any Decoder, configuration key: Key) throws {
            value = try decoder.container(keyedBy: Key.self).decode(T.self, forKey: key)
        }
    }

    private struct Key: CodingKey, ExpressibleByStringLiteral {
        let stringValue: String
        let intValue: Int? = nil

        init(_ name: String) {
            stringValue = name
        }

        init(stringLiteral name: String) {
            stringValue = name
        }

        init?(stringValue name: String) {
            stringValue = name
        }

        init?(intValue _: Int) {
            nil
        }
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
        case let .rejected(code): Self.words(for: code)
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

    public static func words(for code: Int32) -> String {
        var words = [CChar](repeating: 0, count: Int(KODOSI_FAILURE_WORDS_BYTES))
        _ = kodosi_failure_words(code, &words, UInt(words.count))
        return String(decoding: words.prefix { $0 != 0 }.map { UInt8(bitPattern: $0) }, as: UTF8.self)
    }
}
