import AVFoundation
import KodosiBridge

#if os(iOS)
    @MainActor
    public struct TalkAudio: @unchecked Sendable {
        private let before = SoundSetup()
        private let hapticsWhileRecording: Bool
        private let quietAlerts: Bool

        public init() {
            let session = AVAudioSession.sharedInstance()
            hapticsWhileRecording = session.allowHapticsAndSystemSoundsDuringRecording
            quietAlerts = session.prefersNoInterruptionsFromSystemAlerts
        }

        public nonisolated func take(answering: Bool = false) throws {
            let session = AVAudioSession.sharedInstance()
            if answering {
                try session.setCategory(.playAndRecord, mode: .voiceChat, options: [.allowBluetoothHFP, .defaultToSpeaker])
            } else {
                try session.setCategory(.playAndRecord, mode: .default, options: [.allowBluetoothHFP, .bluetoothHighQualityRecording])
            }
            try session.setAllowHapticsAndSystemSoundsDuringRecording(true)
            try session.setPrefersNoInterruptionsFromSystemAlerts(true)
            try session.setActive(true)
        }

        public nonisolated func restore() {
            before.putBack()
            let session = AVAudioSession.sharedInstance()
            try? session.setAllowHapticsAndSystemSoundsDuringRecording(hapticsWhileRecording)
            try? session.setPrefersNoInterruptionsFromSystemAlerts(quietAlerts)
        }

        public func watch(ended: @escaping @MainActor (any Error?) -> Void) -> [any NSObjectProtocol] {
            let center = NotificationCenter.default
            return [
                center.addObserver(forName: AVAudioSession.interruptionNotification, object: nil, queue: .main) { note in
                    let began = (note.userInfo?[AVAudioSessionInterruptionTypeKey] as? UInt) == AVAudioSession.InterruptionType.began.rawValue
                    MainActor.assumeIsolated {
                        if began {
                            ended(nil)
                        }
                    }
                },
                center.addObserver(forName: AVAudioSession.mediaServicesWereResetNotification, object: nil, queue: .main) { _ in
                    MainActor.assumeIsolated {
                        ended(nil)
                    }
                },
            ]
        }
    }
#else
    @MainActor
    struct TalkAudio: Sendable {
        nonisolated func take() throws {}

        nonisolated func restore() {}

        func watch(ended _: @escaping @MainActor (any Error?) -> Void) -> [any NSObjectProtocol] {
            []
        }
    }
#endif
