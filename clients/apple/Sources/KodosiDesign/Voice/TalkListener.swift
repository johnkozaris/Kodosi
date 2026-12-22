import AVFoundation
import KodosiBridge
import os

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
