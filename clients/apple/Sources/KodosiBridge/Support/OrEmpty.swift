/// A field that the runtime leaves out while it is empty.
@propertyWrapper
public struct OrEmpty<Value: HasEmpty>: Decodable, Equatable {
    public var wrappedValue: Value

    public init(wrappedValue: Value) {
        self.wrappedValue = wrappedValue
    }

    public init(from decoder: any Decoder) throws {
        wrappedValue = try Value(from: decoder)
    }
}

extension OrEmpty: Sendable where Value: Sendable {}

public protocol HasEmpty: Decodable, Equatable {
    static var empty: Self { get }
}

extension Bool: HasEmpty {
    public static var empty: Bool { false }
}

extension Int: HasEmpty {
    public static var empty: Int { 0 }
}

extension UInt64: HasEmpty {
    public static var empty: UInt64 { 0 }
}

extension String: HasEmpty {
    public static var empty: String { "" }
}

extension Array: HasEmpty where Element: Decodable & Equatable {
    public static var empty: [Element] { [] }
}

extension Dictionary: HasEmpty where Key: Decodable, Value: Decodable & Equatable {
    public static var empty: [Key: Value] { [:] }
}

extension KeyedDecodingContainer {
    func decode<Value>(_: OrEmpty<Value>.Type, forKey key: Key) throws -> OrEmpty<Value> {
        try OrEmpty(wrappedValue: orEmpty(key))
    }

    func orEmpty<Value: HasEmpty>(_ key: Key) throws -> Value {
        try decodeIfPresent(Value.self, forKey: key) ?? .empty
    }

    func ifPresent<Value: Decodable>(_ key: Key) throws -> Value? {
        try decodeIfPresent(Value.self, forKey: key)
    }

    func callAsFunction<Value: Decodable>(_ key: Key) throws -> Value {
        try decode(Value.self, forKey: key)
    }
}
