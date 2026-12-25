import SwiftUI
#if os(iOS)
    import GameController
#endif

/// The keyboard of a message box. On the Mac the box is an AppKit editor, which has to be asked.
public struct MessageFocus {
    #if os(macOS)
        let focused: Binding<Bool>
        let request: Binding<ComposerTextField.FocusRequest>

        public init(_ focused: Binding<Bool>, request: Binding<ComposerTextField.FocusRequest>) {
            self.focused = focused
            self.request = request
        }
    #else
        let focused: FocusState<Bool>.Binding
        /// Kodosi gives the box the keyboard, so no finger says where the caret goes.
        let asked: Binding<Bool>
    #endif

    public var isFocused: Bool {
        focused.wrappedValue
    }

    /// A keyboard is on the screen for the box. With one of its own, a phone or tablet leaves the caret in an empty box as a Mac does.
    var isRaised: Bool {
        #if os(macOS)
            false
        #else
            isFocused && GCKeyboard.coalesced == nil
        #endif
    }

    public func take() {
        ask(true)
    }

    public func leave() {
        ask(false)
    }

    /// The words went out. A keyboard on the screen makes room for the answer, one of its own stays with the box.
    public func lower() {
        if isRaised { leave() }
    }

    private func ask(_ take: Bool) {
        #if os(macOS)
            request.wrappedValue.request(take)
        #else
            asked.wrappedValue = take && !isFocused
            focused.wrappedValue = take
        #endif
    }
}

/// The keyboard of the message box that a view shows.
@propertyWrapper
public struct BoxFocus: DynamicProperty {
    #if os(macOS)
        @State private var focused = false
        @State private var request = ComposerTextField.FocusRequest()

        public var wrappedValue: MessageFocus {
            MessageFocus($focused, request: $request)
        }
    #else
        @FocusState private var focused: Bool
        @State private var asked = false

        public var wrappedValue: MessageFocus {
            MessageFocus(focused: $focused, asked: $asked)
        }
    #endif

    public init() {}
}

/// The box that a person writes a message in. Return takes the mention that is offered, or sends. Return with Shift or
/// Option writes a new line. Whoever shows the box also shows what `MentionSearch.found` has.
public struct MessageField: View {
    /// Choices of another kind, shown in place of the mentions. Each answers nil while there are none.
    struct Choices {
        let take: () -> Bool?
        let move: (Int) -> Bool?
        let dismiss: () -> Bool?
    }

    @Environment(\.theme) private var theme
    @Environment(\.verticalSizeClass) private var height
    private let prompt: String
    @Binding private var text: String
    @Binding private var mentions: MentionSearch
    private let targets: () -> [MentionTarget]
    private let focus: MessageFocus
    private let lines: Int
    private let enabled: Bool
    private let identifier: String
    private let submit: () -> Void
    private let cancel: () -> Bool
    var choices: Choices?
    /// Something that Return opened stands over the box now.
    var covered = false

    /// `targets` is asked for each key, because a key can come before the view was drawn again.
    public init(
        _ prompt: String, text: Binding<String>, mentions: Binding<MentionSearch>, targets: @escaping () -> [MentionTarget],
        focus: MessageFocus, lines: Int, enabled: Bool = true, identifier: String, submit: @escaping () -> Void,
        cancel: @escaping () -> Bool = { false },
    ) {
        self.prompt = prompt
        _text = text
        _mentions = mentions
        self.targets = targets
        self.focus = focus
        self.lines = lines
        self.enabled = enabled
        self.identifier = identifier
        self.submit = submit
        self.cancel = cancel
    }

    public var body: some View {
        field.onChange(of: mentions.query(in: text, focused: focus.isFocused)) { mentions.queryChanged() }
    }

    private var field: some View {
        #if os(macOS)
            ComposerTextField(
                text: $text, placeholder: prompt, enabled: enabled, maxLines: lines, identifier: identifier,
                isFocused: focus.isFocused, focusRequest: focus.request.wrappedValue, caretRequest: mentions.caretRequest,
                onFocusChange: { isFocused in
                    if focus.isFocused != isFocused {
                        focus.focused.wrappedValue = isFocused
                    }
                },
                onCaretChange: { mentions.caret = $0 },
                onSubmit: takeOrSubmit, onTab: take, onMove: move, onEscape: escape,
            )
        #else
            TextField(prompt, text: $text, selection: $mentions.selection, axis: .vertical)
                .textFieldStyle(.plain).tint(theme.colors.accent)
                .lineLimit(1 ... (height == .compact && focus.isFocused ? 2 : lines))
                .appTextStyle(.body).foregroundStyle(theme.colors.ink)
                .focused(focus.focused)
                .disabled(!enabled)
                .onKeyPress(.return, phases: .down) { press in
                    if press.modifiers.isDisjoint(with: [.shift, .option]) {
                        takeOrSubmit()
                    } else {
                        mentions.breakLine(in: &text)
                    }
                    return .handled
                }
                .onKeyPress(.tab) { take() ? .handled : .ignored }
                .onKeyPress(.upArrow) { move(by: -1) ? .handled : .ignored }
                .onKeyPress(.downArrow) { move(by: 1) ? .handled : .ignored }
                .onKeyPress(.escape) { escape() ? .handled : .ignored }
                // SwiftUI ends the typing when Return of a real keyboard is released, whatever it did.
                .onSubmit {
                    guard focus.isFocused, !covered, let caret = mentions.index(in: text) else { return }
                    Task {
                        mentions.moveCaret(to: caret, in: text)
                        focus.take()
                    }
                }
                .accessibilityIdentifier(identifier)
                .onChange(of: focus.isFocused) { _, active in
                    mentions.focusChanged(asked: active && focus.asked.wrappedValue, in: text)
                    focus.asked.wrappedValue = false
                }
        #endif
    }

    private var found: [MentionTarget] {
        mentions.found(in: text, focused: focus.isFocused, targets: targets())
    }

    private func take() -> Bool {
        if let taken = choices?.take() { return taken }
        guard let target = mentions.current(in: found) else { return false }
        mentions.pick(target, in: &text)
        return true
    }

    private func takeOrSubmit() {
        if !take() { submit() }
    }

    private func move(by offset: Int) -> Bool {
        choices?.move(offset) ?? mentions.move(by: offset, in: found)
    }

    private func escape() -> Bool {
        choices?.dismiss() ?? (mentions.dismiss(in: text, focused: focus.isFocused) || cancel())
    }
}

extension MessageField {
    func offering(_ choices: Choices, covered: Bool) -> Self {
        var field = self
        field.choices = choices
        field.covered = covered
        return field
    }
}
