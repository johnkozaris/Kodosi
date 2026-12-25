import Foundation
import Observation

@MainActor
@Observable
public final class SpeechAccount {
    /// The person's own voice service, as the runtime keeps it.
    public struct State: Decodable, Equatable {
        public var enabled = false
        public var configured = false
        public var region = "us"
        public var voice = ""
        public internal(set) var revision: UInt64 = 0
    }

    private struct Heard: Decodable {
        let stream: String
        let frame: SpeechStream.Frame
    }

    public static let shared = SpeechAccount()
    public private(set) var state = State()
    public var active: UInt64? { state.enabled ? state.revision : nil }

    @ObservationIgnored private(set) weak var commands: CommandSink?
    /// The streams that are open now, by their names.
    @ObservationIgnored var streams: [String: SpeechStream] = [:]

    public func reset(_ commands: CommandSink) {
        self.commands = commands
        state = State()
        closeStreams()
    }

    public func receive(_ event: RuntimeEvent) throws {
        switch event.type {
        case "speech.state":
            let before = active
            state = try event.decoded()
            if active != before { closeStreams() }
        case "speech.frame":
            let heard = try event.decoded(as: Heard.self)
            streams[heard.stream]?.receive(heard.frame)
        default:
            throw UntakenEvent()
        }
    }

    public func save(enabled: Bool, key: String, region: String, voice: String, remove: Bool = false) async throws {
        guard let commands else { throw RuntimeError.unavailable }
        var fields: JSONValue = [
            "revision": .uint(state.revision), "enabled": .bool(enabled), "region": .string(region),
            "voice": .string(voice), "remove": .bool(remove),
        ]
        let trimmed = key.trimmingCharacters(in: .whitespacesAndNewlines)
        if enabled, !remove, !trimmed.isEmpty { fields["key"] = .string(trimmed) }
        _ = try await commands.request("speech.save", fields)
    }

    public func report(_ message: String) {
        commands?.onFailure(message)
    }

    /// A snapshot can restore preferences, but not a missed audio packet or closing frame.
    public func interruptStreams() {
        for stream in Array(streams.values) {
            stream.failed()
        }
    }

    private func closeStreams() {
        for stream in Array(streams.values) {
            stream.close(RuntimeError.accountChanged)
        }
    }
}
