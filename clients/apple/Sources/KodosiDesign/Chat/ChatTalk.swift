import AVFoundation
import KodosiBridge
import os
import SwiftUI

@MainActor
@Observable
public final class ChatTalk {
    public enum Phase: Equatable {
        case off, starting, listening
    }

    public private(set) var phase = Phase.off
    private(set) var turn = TalkTurn()
    public private(set) var level = 0.0
    public var trouble: TalkTrouble?
    public var available: Bool { SpeechAccount.shared.enabled || localAvailable }
    private var localAvailable: Bool
    public private(set) var usingSoniox = false

    @ObservationIgnored private var keep: ((String) -> Void)?
    @ObservationIgnored private var listener: TalkListener?
    @ObservationIgnored private var opening: Task<Void, Never>?
    @ObservationIgnored private var silence: Task<Void, Never>?
    @ObservationIgnored private var lastWords: CheckedContinuation<Void, Never>?
    @ObservationIgnored private var attempt = 0

    @ObservationIgnored private let microphone = TalkMicrophone()

    public init() {
        localAvailable = TalkListener.knownAvailable
    }

    public var words: String {
        turn.words.text
    }

    public func findAvailable() async {
        localAvailable = await TalkListener.available()
    }

    func begin(in chat: SessionChat, names: [String]) {
        guard let target = chat.replyTarget else { return }
        dictate(names: names) { words in chat.keepDictation(words, for: target) }
    }

    public func dictate(names: [String], append: @escaping (String) -> Void) {
        guard phase == .off else { return }
        keep = append
        let speech = SpeechAccount.shared.active
        usingSoniox = speech != nil
        let earlier = microphone.claim { [weak self] in self?.end() }
        trouble = nil
        phase = .starting
        attempt += 1
        let attempt = attempt
        opening = Task {
            await earlier?.value
            guard opens(attempt), !Task.isCancelled else { return }
            guard SpeechAccount.shared.active == speech else { return end() }
            await open(names: names, attempt: attempt, speech: speech)
        }
    }

    /// Done. A recognizer still holds the last words then. It writes them at once when it is asked.
    public func finish() async {
        if phase == .listening, lastWords == nil, let listener {
            silence?.cancel()
            let attempt = attempt
            await withCheckedContinuation { waiting in
                lastWords = waiting
                Task {
                    await listener.settle()
                    // The cloud only takes the question here. Its answer is its next final phrase.
                    guard !usingSoniox else { return }
                    try? await Task.sleep(for: .milliseconds(50))
                    lastWordsCame(attempt)
                }
                Task {
                    try? await Task.sleep(for: .seconds(1))
                    lastWordsCame(attempt)
                }
            }
            guard self.attempt == attempt else { return }
        }
        end()
    }

    private func lastWordsCame(_ attempt: Int) {
        guard self.attempt == attempt else { return }
        lastWords?.resume()
        lastWords = nil
    }

    public func end(keepingWords: Bool = true) {
        lastWordsCame(attempt)
        guard let keep else { return }
        self.keep = nil
        let draft = words.trimmingCharacters(in: .whitespacesAndNewlines)
        phase = .off
        usingSoniox = false
        opening?.cancel()
        silence?.cancel()
        turn = TalkTurn()
        level = 0
        microphone.release { [opening, listener] in
            await opening?.value
            await listener?.stop()
        }
        opening = nil
        listener = nil
        silence = nil
        if keepingWords, !draft.isEmpty { keep(draft) }
    }

    private func open(names: [String], attempt: Int, speech: UInt64?) async {
        do {
            let listener = try await TalkListener.open(
                names: names,
                heard: { [weak self] heard in self?.hear(heard, attempt: attempt) },
                loudness: { [weak self] decibels in self?.hearSound(decibels, attempt: attempt) },
                ended: { [weak self] error in self?.listenerEnded(error, attempt: attempt) },
                meter: nil, soniox: speech,
            )
            guard opens(attempt) else {
                await listener.stop()
                return
            }
            self.listener = listener
            turn = TalkTurn()
            phase = .listening
            silence = Task { [weak self, turn] in
                await turn.waitForPause()
                guard !Task.isCancelled, self?.attempt == attempt else { return }
                self?.end()
            }
        } catch is CancellationError {
            if opens(attempt) {
                end()
            }
        } catch TalkInputFailure.microphoneDenied {
            fail(.microphone, attempt: attempt)
        } catch TalkRecognizer.Failure.unsupported {
            fail(.unsupported, attempt: attempt)
        } catch {
            Logger.app.error("Talking could not start: \(error.localizedDescription, privacy: .public)")
            fail(failure(error), attempt: attempt)
        }
    }

    private func opens(_ attempt: Int) -> Bool {
        self.attempt == attempt && phase == .starting
    }

    private func hear(_ result: TalkResult, attempt: Int) {
        guard self.attempt == attempt, phase == .listening else { return }
        turn.hear(result)
        if usingSoniox, result.final { lastWordsCame(attempt) }
    }

    private func hearSound(_ decibels: Double, attempt: Int) {
        guard self.attempt == attempt, phase == .listening else { return }
        let nextLevel = min(max((decibels + 50) / 45, 0), 1)
        if abs(nextLevel - level) > 0.01 || (nextLevel == 0 && level != 0) {
            level = nextLevel
        }
        turn.sound(decibels)
    }

    private func listenerEnded(_ error: any Error?, attempt: Int) {
        guard self.attempt == attempt, phase != .off else { return }
        if let error, !(error is CancellationError) {
            Logger.app.error("Talking stopped: \(error.localizedDescription, privacy: .public)")
            trouble = failure(error)
        }
        end()
    }

    private func failure(_ error: any Error) -> TalkTrouble {
        if usingSoniox, case let RuntimeError.operation(message) = error {
            return .speech(message)
        }
        return .failed
    }

    private func fail(_ trouble: TalkTrouble, attempt: Int) {
        guard opens(attempt) else { return }
        self.trouble = trouble
        end()
    }
}

enum TalkInputFailure: Error {
    case microphoneDenied, noMicrophone
}

@MainActor
final class TalkListener {
    private let recognizer: any ChatRecognizer
    private let microphone: Microphone
    private let audio: TalkAudio
    private var observers: [any NSObjectProtocol] = []
    private var stopped = false
    private(set) static var knownAvailable = false

    private init(recognizer: any ChatRecognizer, microphone: Microphone) {
        self.recognizer = recognizer
        self.microphone = microphone
        audio = TalkAudio()
    }

    static func open(
        names: [String],
        heard: @escaping @MainActor (TalkResult) -> Void,
        loudness: @escaping @MainActor (Double) -> Void,
        ended: @escaping @MainActor (any Error?) -> Void,
        meter: (@Sendable (Double, TimeInterval) -> Void)?,
        soniox: UInt64? = nil,
    ) async throws -> TalkListener {
        guard await AVAudioApplication.requestRecordPermission() else { throw TalkInputFailure.microphoneDenied }
        try Task.checkCancellation()
        let recognizer: any ChatRecognizer = if let soniox {
            try SonioxRecognizer(revision: soniox)
        } else {
            try await TalkRecognizer.prepare(languages: Locale.preferredLanguages, names: names, shortForm: meter != nil)
        }
        let microphone = Microphone(
            format: recognizer.format,
            feed: { @Sendable buffer in recognizer.hear(buffer) },
            loudness: { @Sendable decibels in Task { @MainActor in loudness(decibels) } },
            meter: meter,
        )
        let listener = TalkListener(recognizer: recognizer, microphone: microphone)
        let engine: AVAudioEngine
        do {
            try await microphone.prepareAudio(audio: listener.audio)
            try Task.checkCancellation()
            try await recognizer.start(heard: heard, ended: ended)
            try Task.checkCancellation()
            engine = try await microphone.start()
        } catch {
            await listener.stop()
            throw error
        }
        listener.watch(engine: engine, ended: ended)
        return listener
    }

    func settle() async {
        guard !stopped else { return }
        await recognizer.settle()
    }

    func stop() async {
        guard !stopped else { return }
        stopped = true
        for observer in observers {
            NotificationCenter.default.removeObserver(observer)
        }
        observers = []
        await microphone.stop(audio: audio)
        await recognizer.stop()
    }

    static func available() async -> Bool {
        if knownAvailable {
            return true
        }
        let found = await TalkRecognizer.available(languages: Locale.preferredLanguages)
        if found {
            knownAvailable = true
        }
        return found
    }

    private func watch(engine: AVAudioEngine, ended: @escaping @MainActor (any Error?) -> Void) {
        observers = audio.watch(ended: ended)
        let center = NotificationCenter.default
        observers.append(center.addObserver(forName: .AVAudioEngineConfigurationChange, object: engine, queue: .main) { [weak self] _ in
            Task { @MainActor [weak self] in
                guard let self, !self.stopped else { return }
                if microphone.meter != nil { return ended(nil) }
                do {
                    try await microphone.restart()
                } catch {
                    if !stopped {
                        ended(error)
                    }
                }
            }
        })
    }
}

private final class Microphone: @unchecked Sendable {
    private static let queue = DispatchQueue(label: "com.kodosi.talk.audio", qos: .userInitiated)
    private var engine: AVAudioEngine?
    private let format: AVAudioFormat
    private let feed: @Sendable (AVAudioPCMBuffer) -> Void
    private let loudness: @Sendable (Double) -> Void
    let meter: (@Sendable (Double, TimeInterval) -> Void)?
    private var tapped = false
    private var audioTaken = false
    private var closed = false

    init(format: AVAudioFormat, feed: @escaping @Sendable (AVAudioPCMBuffer) -> Void, loudness: @escaping @Sendable (Double) -> Void,
         meter: (@Sendable (Double, TimeInterval) -> Void)?)
    {
        self.format = format
        self.feed = feed
        self.loudness = loudness
        self.meter = meter
    }

    func prepareAudio(audio: TalkAudio) async throws {
        try await withCheckedThrowingContinuation { (continuation: CheckedContinuation<Void, any Error>) in
            Self.queue.async {
                guard !self.closed else {
                    continuation.resume(throwing: CancellationError())
                    return
                }
                do {
                    try audio.take()
                    self.audioTaken = true
                    continuation.resume()
                } catch {
                    continuation.resume(throwing: error)
                }
            }
        }
    }

    func start() async throws -> AVAudioEngine {
        try await withCheckedThrowingContinuation { continuation in
            Self.queue.async {
                guard !self.closed else {
                    continuation.resume(throwing: CancellationError())
                    return
                }
                do {
                    let engine = try self.startOnQueue()
                    continuation.resume(returning: engine)
                } catch {
                    continuation.resume(throwing: error)
                }
            }
        }
    }

    func restart() async throws {
        try await withCheckedThrowingContinuation { (continuation: CheckedContinuation<Void, any Error>) in
            Self.queue.async {
                guard !self.closed else {
                    continuation.resume()
                    return
                }
                do {
                    self.stopOnQueue()
                    _ = try self.startOnQueue()
                    continuation.resume()
                } catch {
                    continuation.resume(throwing: error)
                }
            }
        }
    }

    func stop(audio: TalkAudio) async {
        await withCheckedContinuation { continuation in
            Self.queue.async {
                self.closed = true
                self.stopOnQueue()
                if self.audioTaken {
                    self.audioTaken = false
                    audio.restore()
                }
                continuation.resume()
            }
        }
    }

    private func startOnQueue() throws -> AVAudioEngine {
        let engine = engine ?? AVAudioEngine()
        self.engine = engine
        try engine.inputNode.installTalkTap(words: format, feed: feed, loudness: loudness, meter: meter)
        tapped = true
        engine.prepare()
        try engine.start()
        return engine
    }

    private func stopOnQueue() {
        guard let engine else { return }
        engine.stop()
        if tapped {
            engine.inputNode.removeTap(onBus: 0)
            tapped = false
        }
    }
}
