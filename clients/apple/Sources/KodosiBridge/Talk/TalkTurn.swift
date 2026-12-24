import Foundation
import Observation

/// One dictation. A pause finishes the draft. Only the composer can send it.
@MainActor
@Observable
public final class TalkTurn {
    public private(set) var words = TalkWords()
    @ObservationIgnored private var voice = TalkVoice()
    @ObservationIgnored private var lastSound = ContinuousClock.now
    @ObservationIgnored private var lastWord = ContinuousClock.now

    public init() {}

    public func hear(_ result: TalkResult) {
        if words.hear(result) {
            lastWord = .now
            lastSound = lastWord
        }
    }

    public func sound(_ decibels: Double) {
        if voice.hears(decibels, at: Date()) { lastSound = .now }
    }

    public func waitForPause() async {
        while !Task.isCancelled {
            // Background noise alone cannot keep the microphone open.
            let idle = lastWord + .seconds(30)
            let pause = (words.isEmpty ? ContinuousClock.now : lastSound) + .seconds(6)
            let deadline = min(idle, pause)
            guard deadline > .now else { return }
            try? await Task.sleep(until: deadline, clock: .continuous)
        }
    }
}
