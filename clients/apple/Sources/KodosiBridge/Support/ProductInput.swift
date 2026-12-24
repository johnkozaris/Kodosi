import Foundation

public enum ProductInput {
    public static let reportNoteBytes = 1000

    /// What a person hears when a paste is too long for the place it goes to.
    public static var pasteTooLarge: String {
        String(localized: "That paste is too large, so Kodosi did not send it.", bundle: .module)
    }

    public static func clip(_ text: String, bytes: Int) -> String {
        guard text.utf8.count > bytes else { return text }
        var result = ""
        var used = 0
        for character in text {
            let size = String(character).utf8.count
            guard used + size <= bytes else { break }
            result.append(character)
            used += size
        }
        return result
    }
}
