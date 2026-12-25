#if os(macOS)
    import AppKit
#else
    import UIKit
    import UniformTypeIdentifiers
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

    /// Clipboard managers do not keep it. On the iPhone it stays there, and only for three minutes.
    static func copySecret(_ words: String) {
        #if os(macOS)
            copy(words)
            NSPasteboard.general.setData(Data(), forType: NSPasteboard.PasteboardType("org.nspasteboard.ConcealedType"))
        #else
            UIPasteboard.general.setItems(
                [[UTType.utf8PlainText.identifier: words]],
                options: [.localOnly: true, .expirationDate: Date.now.addingTimeInterval(180)],
            )
        #endif
    }
}
