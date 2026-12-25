import Foundation
import Observation

public enum KeepAwake: String, CaseIterable, Decodable, Sendable {
    case agents
    case always
    case never
}

public struct ComputerPower: Decodable, Equatable, Sendable {
    public enum Busy: String, Decodable, Sendable {
        case waking
        case testing
    }

    public enum System: String, Decodable, Sendable {
        case mac
        case windows
        case linux
    }

    public enum Wakes: String, Decodable, Sendable {
        case tested
        case untested
        case blocked
    }

    public enum Away: String, Decodable, Sendable {
        case asleep
        case offline
    }

    /// Empty for this computer while nobody is signed in.
    public let deviceId: String
    public let label: String
    /// This device.
    public let here: Bool
    public let online: Bool
    /// A session can start on it from this device now.
    public let canStart: Bool
    public let canSleep: Bool
    /// What it is and whether it is away, in a few words.
    public let kind: String?
    public let system: System?
    public let away: Away?
    public let wakes: Wakes?
    public let note: String?
    public let problem: String?
    public let sleepWarning: String?
    public let canWake: Bool
    public let canTest: Bool
    public let busy: Busy?
    public let keepAwake: KeepAwake?
    public let checkLocalNetwork: Bool?
}

/// The person's computers, as the runtime lists them. No app works out which device is one, or what it can do now.
@MainActor
@Observable
public final class PowerStore {
    /// This computer first, if this device is one.
    public private(set) var list: [ComputerPower] = []
    @ObservationIgnored private let commands: CommandSink

    public init(commands: CommandSink) {
        self.commands = commands
    }

    public func forgetComputers() {
        list = []
    }

    public func receive(_ event: RuntimeEvent) throws {
        guard event.type == "power.state" else { throw UntakenEvent() }
        list = try event.value("computers", as: [ComputerPower].self)
    }

    public subscript(deviceId: String?) -> ComputerPower? {
        deviceId.flatMap { id in list.first { $0.deviceId == id } }
    }

    public func system(of deviceId: String?) -> ComputerPower.System? {
        self[deviceId]?.system
    }

    /// The computers where a session can start from this device now.
    public var startable: [ComputerPower] {
        list.filter(\.canStart)
    }

    public var asleep: [ComputerPower] {
        list.filter { $0.away == .asleep }
    }

    /// The computer that a session runs on: this one when the session names none.
    public func computer(of deviceId: String?) -> ComputerPower? {
        deviceId.map { self[$0] } ?? list.first(where: \.here)
    }

    public func keepAwake(_ choice: KeepAwake) {
        commands.perform("power.keepAwake", ["keepAwake": .string(choice.rawValue)])
    }

    public func keepAwake(_ choice: KeepAwake, on computer: String) {
        commands.perform("power.keepAwake", ["keepAwake": .string(choice.rawValue), "computer": .string(computer)])
    }

    public func sleep(_ confirmed: ComputerPower) {
        guard self[confirmed.deviceId] == confirmed, confirmed.canSleep else { return }
        commands.perform("power.sleep", ["computer": .string(confirmed.deviceId)])
    }

    public func wake(_ deviceId: String) {
        commands.perform("power.wake", ["deviceId": .string(deviceId)])
    }

    public func testWake(_ confirmed: ComputerPower) {
        guard self[confirmed.deviceId] == confirmed, confirmed.canTest else { return }
        commands.perform("power.test", ["deviceId": .string(confirmed.deviceId)])
    }
}
