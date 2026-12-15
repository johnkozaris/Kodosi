import Foundation
import KodosiBridge
import KodosiDesign

struct MeetingTarget: Decodable, Equatable {
    let sessionId: String
    let incarnationId: String
    let agent: String

    init?(_ session: RuntimeSession) {
        guard session.kind == .local, session.canControl, session.agent.isAgent, !session.isDosi else { return nil }
        sessionId = session.id
        incarnationId = session.incarnationId
        agent = session.agent.rawValue
    }

    var json: JSONValue {
        .object(["sessionId": .string(sessionId), "incarnationId": .string(incarnationId), "agent": .string(agent)])
    }
}

struct Meeting: Decodable {
    let call: String
    let source: String
    let file: String
}

extension CommandSink {
    func startMeeting(_ source: String, target: MeetingTarget?, notes: Bool, room: Bool) async throws -> Meeting {
        try await request("meeting.start", [
            "source": .string(source), "target": target?.json ?? .null,
            "utcOffsetMinutes": .int(Int64(TimeZone.current.secondsFromGMT() / 60)),
            "notes": .bool(notes), "room": .bool(room),
        ]).value("meeting")
    }

    func hear(call: String, side: CallListenSide, words: [CallListenWord], until: Double) {
        func milliseconds(_ seconds: Double) -> JSONValue {
            .int(Int64((min(86400, max(0, seconds)) * 1000).rounded()))
        }

        let words = words.map { word -> JSONValue in
            var fields: [String: JSONValue] = [
                "text": .string(word.text), "start": milliseconds(word.start), "end": milliseconds(word.end),
            ]
            if let speaker = word.speaker { fields["speaker"] = .int(Int64(speaker)) }
            return .object(fields)
        }
        perform("meeting.heard", [
            "call": .string(call), "side": .string(side.rawValue), "words": .array(words), "until": milliseconds(until),
        ])
    }

    func stopMeeting(_ call: String) async throws {
        _ = try await request("meeting.stop", ["call": .string(call)])
    }
}

private struct MeetingAction: Decodable {
    enum Kind: String, Decodable { case sources, start, status, stop }
    let kind: Kind
    let source: String?
    let notes: Bool?
    let everyoneKnows: Bool?
}

extension AppDependencies {
    func startMeeting(_ source: CallListenSource, target: MeetingTarget?, notes: Bool) {
        guard !listener.busy, !listener.recordingOnHost else { return }
        if let target {
            guard session(target.sessionId).flatMap(MeetingTarget.init) == target else { return }
        } else {
            guard canAskDosi else { return }
            workbench.openDosi()
        }
        dosiDictation.end()
        listener.start(source, target: target, notes: notes)
    }

    func receiveMeeting(_ event: RuntimeEvent) throws {
        switch event.type {
        case "meeting.state":
            listener.follow(event.string("call"))
        case "meeting.notice":
            errorMessage = event.string("message")
        case "meeting.request":
            let ticket: String = try event.value("ticket")
            let target: MeetingTarget? = try event.value("target")
            let action: MeetingAction = try event.value("action")
            commandSink.perform("meeting.reply", [
                "ticket": .string(ticket), "report": .object(controlMeeting(action, target: target)),
            ])
        default:
            break
        }
    }

    private func controlMeeting(_ action: MeetingAction, target: MeetingTarget?) -> [String: JSONValue] {
        func failure(_ message: String) -> [String: JSONValue] {
            ["state": .string("failed"), "message": .string(message)]
        }
        switch action.kind {
        case .sources:
            let names = listener.driver.apps().map(\.name).filter { !$0.isEmpty && $0.utf8.count <= 200 }
            return ["state": .string("sources"), "apps": .array(names.prefix(256).map(JSONValue.string))]
        case .start:
            guard !listener.busy, !listener.recordingOnHost else {
                return failure(String(localized: "A meeting is already being recorded."))
            }
            guard action.everyoneKnows == true, let name = action.source, let notes = action.notes,
                  let source = CallListenSource.named(name, in: listener.driver.apps())
            else {
                return failure(String(localized: "Choose a meeting source."))
            }
            startMeeting(source, target: target, notes: notes)
            guard listener.busy else {
                return failure(listener.downloadError?.message ?? String(localized: "This session is not available"))
            }
            if !atWorkbench { askAttention() }
        case .stop:
            if listener.target == target { listener.stop() }
        case .status:
            break
        }
        guard listener.target == target else { return ["state": .string("off")] }
        switch listener.phase {
        case .preparing: return ["state": .string("preparing")]
        case .stopping: return ["state": .string("stopping")]
        case .listening:
            guard let call = listener.call else { return ["state": .string("stopping")] }
            return ["state": .string("recording"), "source": .string(call.source), "file": .string(call.file)]
        case .off: return listener.problem.map(failure) ?? ["state": .string("off")]
        }
    }
}
