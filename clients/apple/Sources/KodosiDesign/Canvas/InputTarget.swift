import KodosiBridge
import SwiftUI
#if os(macOS)
    import AppKit
#else
    import UIKit
#endif

@MainActor
protocol InputTarget: AnyObject {
    func placement(in size: CGSize) -> VideoPlacement?
    #if os(iOS)
        func zoom(by factor: CGFloat, at anchor: CGPoint, in view: CGSize)
        func pan(by distance: CGSize, in view: CGSize)
    #endif
    var canPaste: Bool { get }
    func pasteFromDevice()
    func send(_ input: ViewerInput)
    func cancelButton(_ release: ViewerInput)
}

extension BrowserFeed: InputTarget {
    var canPaste: Bool {
        takesWords
    }

    func pasteFromDevice() {
        guard canPaste else { return }
        let menu = window.menu
        paste(Pasteboard.text(), from: menu)
    }

    func cancelButton(_: ViewerInput) {
        send(.cancelInput)
    }
}

extension ScreenFeed: InputTarget {
    var canPaste: Bool {
        canControl && !window
    }

    func pasteFromDevice() {
        guard canPaste else { return }
        if let text = Pasteboard.text() {
            paste(text)
        } else {
            // Without words to send, the other computer pastes what it copied itself, such as a picture.
            strike("KeyV", typed: "v", modifiers: .meta)
        }
    }
}

extension InputTarget {
    func cancelButton(_ release: ViewerInput) {
        send(release)
    }

    func type(_ text: String) {
        for character in text {
            if let key = ViewerKeys.key(character: character) {
                send(.key(.keyDown, key: key.named ?? String(character), code: key.code, text: String(character), keyCode: key.windows))
                send(.key(.keyUp, key: key.named ?? String(character), code: key.code, keyCode: key.windows))
            } else {
                send(.text(String(character)))
            }
        }
    }

    func press(_ key: ViewerKeys.Key, typed: String?, down: Bool, modifiers: ViewerInput.Modifiers) {
        send(.key(key, typed: typed, down: down, modifiers: modifiers))
    }

    /// Presses a key and lets it go.
    func strike(_ code: String, typed: String? = nil, modifiers: ViewerInput.Modifiers = []) {
        guard let key = ViewerKeys.key(code: code) else { return }
        press(key, typed: typed, down: true, modifiers: modifiers)
        press(key, typed: typed, down: false, modifiers: modifiers)
    }
}

extension ViewerInput.Modifiers {
    #if os(macOS)
        typealias Flags = NSEvent.ModifierFlags
        private static let names: [(Flags, Self)] = [(.option, .alt), (.control, .control), (.command, .meta), (.shift, .shift)]
    #else
        typealias Flags = UIKeyModifierFlags
        private static let names: [(Flags, Self)] = [(.alternate, .alt), (.control, .control), (.command, .meta), (.shift, .shift)]
    #endif

    init(_ flags: Flags) {
        self = Self(Self.names.compactMap { flags.contains($0) ? $1 : nil })
    }
}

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
