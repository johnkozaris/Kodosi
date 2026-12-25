import Foundation

/// The bytes of a runtime call that writes its answer into a buffer and returns the answer's length.
/// An answer longer than the first buffer is asked for again, into a buffer of that length.
public func runtimeAnswer(first: Int = 4096, _ ask: (UnsafeMutablePointer<UInt8>?, UInt) -> Int64) -> Data? {
    var out = Data(count: first)
    func read() -> Int {
        out.withUnsafeMutableBytes { buffer in
            Int(ask(buffer.bindMemory(to: UInt8.self).baseAddress, UInt(buffer.count)))
        }
    }
    var length = read()
    if length > out.count {
        out = Data(count: length)
        length = read()
    }
    return (0 ... out.count).contains(length) ? out.prefix(length) : nil
}

extension String {
    /// The text that a runtime call wrote into a buffer, up to its zero.
    init(runtime buffer: [CChar]) {
        self.init(decoding: buffer.prefix { $0 != 0 }.map { UInt8(bitPattern: $0) }, as: UTF8.self)
    }
}

/// A rule of the runtime: a state and an action go in, the next state and what follows from it come out. The app keeps the
/// state as the runtime gave it. Tests run without the runtime and put their own rule in its place.
public typealias RuntimeRule = @MainActor (_ state: Data, _ action: Data) -> Data?

@MainActor
public func runtimeRule(
    _ call: @escaping @Sendable (UnsafePointer<UInt8>?, UInt, UnsafePointer<UInt8>?, UInt, UnsafeMutablePointer<UInt8>?, UInt) -> Int64,
) -> RuntimeRule {
    { state, action in
        runtimeAnswer(first: 16384) { out, capacity in
            state.withUnsafeBytes { state in
                action.withUnsafeBytes { action in
                    call(state.bindMemory(to: UInt8.self).baseAddress, UInt(state.count),
                         action.bindMemory(to: UInt8.self).baseAddress, UInt(action.count), out, capacity)
                }
            }
        }
    }
}

/// The state behind a rule, and what the rule answered last.
@MainActor
public struct RuleState<Step: Decodable> {
    private var kept = Data()
    private let name: String

    /// `name` is the field of the answer that holds the next state.
    public init(_ name: String, first: JSONValue? = nil) {
        self.name = name
        kept = first?.encoded() ?? Data()
    }

    /// Takes one action. A `dry` one only asks what would follow.
    public mutating func take(_ action: JSONValue, by rule: RuntimeRule, dry: Bool = false) -> Step? {
        guard let action = action.encoded(), let answer = rule(kept, action),
              let step = try? JSONDecoder().decode(Step.self, from: answer),
              let fields = try? JSONSerialization.jsonObject(with: answer) as? [String: Any], let state = fields[name],
              let next = try? JSONSerialization.data(withJSONObject: state, options: .fragmentsAllowed) else { return nil }
        if !dry { kept = next }
        return step
    }
}
