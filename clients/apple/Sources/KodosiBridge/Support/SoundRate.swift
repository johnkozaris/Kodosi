import KodosiKit

/// How many samples a second the runtime takes of what a person says, and gives of what Kodosi says.
public enum SoundRate {
    public static let microphone = Double(KODOSI_MICROPHONE_RATE)
    public static let voice = Double(KODOSI_VOICE_RATE)
}
