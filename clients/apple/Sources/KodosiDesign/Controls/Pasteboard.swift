#if os(macOS)
    import AppKit
#else
    import UIKit
#endif

@MainActor
public enum Pasteboard {
    static func text() -> String? {
        #if os(macOS)
            let text = NSPasteboard.general.string(forType: .string)
        #else
            let text = UIPasteboard.general.string
        #endif
        return text?.isEmpty == false ? text : nil
    }

    public static func copy(_ words: String) {
        #if os(macOS)
            NSPasteboard.general.clearContents()
            NSPasteboard.general.setString(words, forType: .string)
        #else
            UIPasteboard.general.string = words
        #endif
    }
}
