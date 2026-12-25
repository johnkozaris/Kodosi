import AppKit
import CoreAudio
import KodosiBridge
import KodosiDesign
import KodosiKit
import KodosiListen
import Observation

@MainActor
@Observable
final class CallListener {
    enum Phase: Equatable {
        case off
        case preparing
        case listening
        case stopping
        case stopFailed(String)
    }

    enum AudioIssue {
        case microphone, systemAudio, noCallAudio, quiet
    }

    private(set) var phase = Phase.off
    private(set) var target: MeetingTarget?
    private(set) var recordingOnHost = false
    private(set) var usingSoniox = false
    private(set) var problem: String?
    private(set) var source: ListenSource?
    private(set) var since: Date?
    private(set) var levels: [ListenSide: Double] = [:]
    var audioIssue: AudioIssue?
    var notes: Bool {
        didSet { defaults.set(notes, forKey: Self.notesKey) }
    }

    var started: ((MeetingTarget?) -> Void)?

    let models: SpeechModels
    @ObservationIgnored private let commands: CommandSink
    @ObservationIgnored private let defaults: UserDefaults
    @ObservationIgnored private var session: ListenSession?
    @ObservationIgnored private(set) var call: Meeting?
    @ObservationIgnored private var starting: Task<Void, Never>?
    @ObservationIgnored private var awaitingCall = false
    @ObservationIgnored private var incomplete = false
    @ObservationIgnored private var unsent: [(side: ListenSide, words: [ListenWord], until: Double)] = []
    @ObservationIgnored private var events: AsyncStream<ListenEvent>.Continuation?
    @ObservationIgnored private var hearing: Task<Void, Never>?
    @ObservationIgnored private var sleeps: any NSObjectProtocol?

    private static let notesKey = "listen.notes"

    init(commands: CommandSink, folder: URL, defaults: UserDefaults) {
        self.commands = commands
        models = SpeechModels(folder: folder, defaults: defaults)
        self.defaults = defaults
        notes = defaults.object(forKey: Self.notesKey) as? Bool ?? true
        sleeps = NSWorkspace.shared.notificationCenter.addObserver(
            forName: NSWorkspace.willSleepNotification, object: nil, queue: .main,
        ) { [weak self] _ in
            MainActor.assumeIsolated { self?.stop() }
        }
    }

    isolated deinit {
        if let sleeps {
            NSWorkspace.shared.notificationCenter.removeObserver(sleeps)
        }
    }

    var busy: Bool {
        phase != .off
    }

    func start(_ source: ListenSource, target: MeetingTarget?, notes: Bool, speech: UInt64? = nil) {
        guard !busy, !recordingOnHost, speech != nil || models.failure?.retryable != false else { return }
        usingSoniox = speech != nil
        self.target = target
        self.source = source
        problem = nil
        incomplete = false
        audioIssue = nil
        levels = [:]
        phase = .preparing
        let (stream, events) = AsyncStream<ListenEvent>.makeStream()
        self.events = events
        hearing = Task { [weak self] in
            for await event in stream {
                guard !Task.isCancelled else { return }
                self?.take(event)
            }
        }
        let before = starting
        starting = Task {
            await before?.value
            await open(source, target: target, notes: notes, events: events, speech: speech)
        }
    }

    func stop(incomplete: Bool = false) {
        if incomplete { self.incomplete = true }
        switch phase {
        case .off, .stopping:
            return
        case .preparing:
            starting?.cancel()
            if awaitingCall {
                phase = .stopping
            } else {
                finish()
            }
        case .stopFailed:
            finish()
        case .listening:
            phase = .stopping
            if let session {
                Task { await session.stop() }
            }
        }
    }

    func follow(_ id: String?) {
        if let call, call.call != id {
            if phase == .stopping, session == nil {
                self.call = nil
                unsent.removeAll()
                phase = .off
            } else {
                drop()
            }
        }
        recordingOnHost = id != nil
    }

    func drop() {
        awaitingCall = false
        call = nil
        target = nil
        unsent.removeAll()
        if phase == .stopping, session == nil {
            finish()
        } else {
            stop()
        }
        audioIssue = nil
        problem = nil
    }

    func end(within limit: Duration) async {
        stop()
        await waitUntil(atMost: limit) { self.phase == .off }
    }

    private func open(_ source: ListenSource, target: MeetingTarget?, notes: Bool, events: AsyncStream<ListenEvent>.Continuation, speech: UInt64?) async {
        do {
            try Task.checkCancellation()
            MessageReader.shared.stop()
            await TalkMicrophone.releaseCurrent()
            try Task.checkCancellation()
            try await ListenSession.allowMicrophone()
            let language = models.language
            let loaded = speech == nil ? try await models.load(for: language) : nil
            try Task.checkCancellation()
            let name = switch source.kind {
            case .everything: String(localized: "the sound of this Mac")
            case .room: String(localized: "this room")
            case .app: source.name
            }
            awaitingCall = true
            let result = await Task { [commands] in
                try await commands.startMeeting(name, target: target, notes: notes, room: source.kind == .room)
            }.result
            guard awaitingCall else { return }
            awaitingCall = false
            guard !Task.isCancelled else {
                call = try? result.get()
                finish()
                return
            }
            let active = try result.get()
            call = active
            let session: ListenSession
            if let speech {
                session = try await streaming(source, call: active.call, revision: speech, events: events)
            } else if let loaded {
                session = try await ListenSession.start(source, language: Locale.Language(identifier: language), models: loaded) {
                    events.yield($0)
                }
            } else {
                throw RuntimeError.unavailable
            }
            guard !Task.isCancelled else {
                await session.stop()
                return
            }
            self.session = session
            since = Date()
            phase = .listening
            started?(target)
        } catch {
            guard !Task.isCancelled else { return }
            report(error)
            finish()
        }
    }

    private func streaming(_ source: ListenSource, call: String, revision: UInt64, events: AsyncStream<ListenEvent>.Continuation) async throws -> ListenSession {
        func make(_ side: ListenSide) throws -> SpeechStream {
            let stream = try SpeechStream(revision: revision, source: [
                "kind": "meeting", "call": .string(call), "side": .string(side.rawValue),
                "languages": SpeechStream.languages,
            ])
            stream.onClose = { error in
                if let error { events.yield(.ended(error)) }
            }
            return stream
        }
        let others = try make(.others)
        let you = try source.kind == .room ? nil : make(.you)
        do {
            try await others.open()
            try await you?.open()
            try Task.checkCancellation()
            return try ListenSession.stream(source, others: SonioxSide(stream: others), you: you.map { SonioxSide(stream: $0) }) {
                events.yield($0)
            }
        } catch {
            others.cancel()
            you?.cancel()
            throw error
        }
    }

    private func report(_ error: any Error) {
        incomplete = true
        switch error as? ListenFailure {
        case .microphoneDenied:
            audioIssue = .microphone
        case let .noSound(status) where source?.kind != .room:
            audioIssue = status == kAudioDevicePermissionsError ? .systemAudio : .noCallAudio
        default:
            let message = error.localizedDescription
            problem = message
            commands.onFailure(message)
            return
        }
        problem = audioIssue?.message
    }

    private func take(_ event: ListenEvent) {
        switch event {
        case let .heard(side, words, until):
            guard let call else { return }
            unsent.append((side, words, until))
            do {
                try sendWords(to: call.call)
            } catch RuntimeError.rejected(Int32(KODOSI_FFI_BUSY)) {
                // These words go with the next ones, or when the recording ends.
            } catch {
                report(error)
                stop()
            }
        case let .level(side, level):
            levels[side] = level
            if side == .others, level > 0, audioIssue == .quiet {
                audioIssue = nil
            }
        case let .silent(side):
            if side == .others, source?.kind != .room, audioIssue == nil {
                audioIssue = .quiet
            }
        case let .ended(error?):
            report(error)
            stop()
        case .ended(nil):
            finish()
        }
    }

    private func sendWords(to id: String) throws {
        while let batch = unsent.first {
            do {
                try commands.hear(call: id, side: batch.side, words: batch.words, until: batch.until) { [weak self] error in
                    guard let self, call?.call == id else { return }
                    commands.report(error)
                    stop(incomplete: true)
                }
            } catch let RuntimeError.rejected(code) where code == Int32(KODOSI_FFI_PAYLOAD_TOO_LARGE) || code == Int32(KODOSI_FFI_DESER_FAILED) {
                // Retrying this batch would also prevent the final stop command.
                report(RuntimeError.rejected(code))
                stop()
            }
            unsent.removeFirst()
        }
    }

    private func finish() {
        session = nil
        events?.finish()
        events = nil
        hearing?.cancel()
        hearing = nil
        since = nil
        levels = [:]
        if audioIssue == .quiet { audioIssue = nil }
        guard let id = call?.call else {
            phase = .off
            return
        }
        phase = .stopping
        Task {
            do {
                try await Busy.retry {
                    guard call?.call == id else { return }
                    try sendWords(to: id)
                    try await commands.stopMeeting(id, incomplete: incomplete)
                    if call?.call == id { follow(nil) }
                }
            } catch {
                guard call?.call == id else { return }
                phase = .stopFailed(error.localizedDescription)
                commands.onFailure(error.localizedDescription)
            }
        }
    }
}

extension ListenFailure: LocalizedError {
    package var errorDescription: String? {
        switch self {
        case .microphoneDenied: String(localized: "Allow the microphone for Kodosi in System Settings.")
        case .noMicrophone: String(localized: "This Mac has no microphone that Kodosi can use.")
        case .languageUnsupported: String(localized: "This Mac cannot write down this language. Choose another language.")
        case .noSound: String(localized: "Couldn't start audio capture.")
        }
    }
}

private actor SonioxSide: Recognizer {
    private let stream: SpeechStream
    private var next = ContinuousClock.now

    init(stream: SpeechStream) {
        self.stream = stream
    }

    func hear(_ samples: [Float]) async throws -> Recognized {
        // Catch up after a delayed tap at most twice as fast as real time.
        let now = ContinuousClock.now
        if next > now + .milliseconds(500) {
            try await Task.sleep(until: next - .milliseconds(500))
        }
        next = max(now, next) + .seconds(Double(samples.count) / (2 * SoundRate.microphone))
        let pcm = samples.map { Int16(clamping: Int(max(-1, min(1, $0)) * 32767)) }
        try pcm.withUnsafeBytes { try stream.audio(Data($0)) }
        // The recording runtime applies final words directly on the same call clock.
        return Recognized()
    }

    func finish() async throws -> Recognized {
        try await stream.finish()
        return Recognized()
    }
}
