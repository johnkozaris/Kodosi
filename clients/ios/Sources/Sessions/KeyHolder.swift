import KodosiApp
import SwiftUI
import UIKit

/// What a hardware keyboard typed.
enum HeldKey {
    case text(String)
    case press(UIKeyboardHIDUsage, UIKeyModifierFlags)

    fileprivate var endsLine: Bool {
        switch self {
        case .press(.keyboardReturnOrEnter, _), .press(.keyboardEscape, _): true
        default: false
        }
    }
}

extension [HeldKey] {
    /// The keys as words for a message. A Return does not send it, because the person has not seen the chat yet.
    var words: String {
        reduce(into: "") { words, key in
            switch key {
            case let .text(text): words += text
            case .press(.keyboardDeleteOrBackspace, _): _ = words.popLast()
            case .press: break
            }
        }
    }
}

/// Has the hardware keyboard from the moment a person opens a session until the session can take their keys.
struct KeyHolder: UIViewRepresentable {
    let typeAhead: TypeAhead<HeldKey>
    /// Gets a key that does not wait.
    let give: (HeldKey) -> Void

    func makeUIView(context _: Context) -> KeyHolderView {
        KeyHolderView()
    }

    func updateUIView(_ view: KeyHolderView, context _: Context) {
        view.typed = { [typeAhead, give] key in
            if !typeAhead.takes(key, at: ProcessInfo.processInfo.systemUptime, endsLine: key.endsLine) { give(key) }
        }
    }
}

final class KeyHolderView: UIView, UIKeyInput {
    fileprivate var typed: (HeldKey) -> Void = { _ in }
    /// In place of the keyboard on the screen.
    private let nothing = UIView()

    /// Without text the system keeps Delete to itself.
    let hasText = true

    override var canBecomeFirstResponder: Bool { true }
    override var inputView: UIView? { nothing }

    override func didMoveToWindow() {
        super.didMoveToWindow()
        if window != nil { becomeFirstResponder() }
    }

    func insertText(_ text: String) {
        typed(text == "\n" ? .press(.keyboardReturnOrEnter, []) : .text(text))
    }

    func deleteBackward() {
        typed(.press(.keyboardDeleteOrBackspace, []))
    }

    /// The keys that are no text. The others come as text.
    override func pressesBegan(_ presses: Set<UIPress>, with event: UIPressesEvent?) {
        let others = presses.filter { press in
            guard let key = press.key, !key.modifierFlags.contains(.command),
                  key.modifierFlags.contains(.control) || key.keyCode == .keyboardTab || key.characters.hasPrefix("UIKeyInput")
            else { return true }
            typed(.press(key.keyCode, key.modifierFlags.intersection([.shift, .control, .alternate])))
            return false
        }
        if !others.isEmpty { super.pressesBegan(others, with: event) }
    }
}
