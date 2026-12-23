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
        switch error {
        case let RuntimeError.operation(message) where usingSoniox, let RuntimeError.timedOut(message) where usingSoniox: .speech(message)
        default: .failed
        }
    }

    private func fail(_ trouble: TalkTrouble, attempt: Int) {
        guard opens(attempt) else { return }
        self.trouble = trouble
        end()
    }
}
