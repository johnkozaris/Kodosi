import KodosiKit

/// How many samples a second the runtime takes of what a person says, and gives of what Kodosi says and a page plays.
public enum SoundRate {
    public static let microphone = Double(KODOSI_MICROPHONE_RATE)
    public static let voice = Double(KODOSI_VOICE_RATE)
    static let page = Double(KODOSI_VIDEO_SOUND_RATE)
}
