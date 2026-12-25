#if os(iOS)
    import AVFAudio

    /// How the phone's sound was set up before Kodosi took it. Afterwards it goes back to that.
    public struct SoundSetup: @unchecked Sendable {
        private let category: AVAudioSession.Category
        private let mode: AVAudioSession.Mode
        private let options: AVAudioSession.CategoryOptions

        public init() {
            let session = AVAudioSession.sharedInstance()
            category = session.category
            mode = session.mode
            options = session.categoryOptions
        }

        public func putBack() {
            let session = AVAudioSession.sharedInstance()
            try? session.setActive(false, options: .notifyOthersOnDeactivation)
            try? session.setCategory(category, mode: mode, options: options)
        }
    }
#endif
