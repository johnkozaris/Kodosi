import Foundation

/// What the runtime says to the app, in its order.
public enum RuntimeNews: Sendable {
    case event(RuntimeEvent)
    /// A whole frame that came through a pipe.
    case frame(Data, pipe: String)
}

/// Nobody in the app takes an event of this type.
public struct UntakenEvent: Error {
    public init() {}
}

/// News from the runtime. Whoever needs something of it reads that in the type that it has.
public struct RuntimeEvent: DecodableWithConfiguration, Sendable {
    /// What comes many times a second, or can be large. It is read beside the main thread.
    public enum Frequent: Sendable {
        case sessions(SessionList)
        case dosi(DosiItem)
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
