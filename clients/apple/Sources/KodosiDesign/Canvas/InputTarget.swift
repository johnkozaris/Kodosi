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
        } else if let key = ViewerKeys.key(macKeyCode: 9) {
            // Without words to send, the other computer pastes what it copied itself, such as a picture.
            press(key, typed: "v", down: true, modifiers: .meta)
            press(key, typed: "v", down: false, modifiers: .meta)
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
}

extension ViewerKeys {
    static func key(character: Character) -> Key? {
        guard let ascii = character.asciiValue else { return nil }
        switch character {
        case "a" ... "z", "A" ... "Z":
            let upper = Character(character.uppercased())
            return Key(code: "Key\(upper)", named: nil, windows: Int(upper.asciiValue ?? ascii))
        case "0" ... "9":
            return Key(code: "Digit\(character)", named: nil, windows: Int(ascii))
        case " ":
            return Key(code: "Space", named: " ", windows: 32)
        default:
            return nil
        }
    }
}

#if os(macOS)
    extension ViewerInput.Modifiers {
        init(_ flags: NSEvent.ModifierFlags) {
            self = []
            if flags.contains(.option) {
                insert(.alt)
            }
            if flags.contains(.control) {
                insert(.control)
            }
            if flags.contains(.command) {
                insert(.meta)
            }
            if flags.contains(.shift) {
                insert(.shift)
            }
        }
    }
#else
    extension ViewerInput.Modifiers {
        init(_ flags: UIKeyModifierFlags) {
            self = []
            if flags.contains(.alternate) {
                insert(.alt)
            }
            if flags.contains(.control) {
                insert(.control)
            }
            if flags.contains(.command) {
                insert(.meta)
            }
            if flags.contains(.shift) {
                insert(.shift)
            }
        }
    }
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
