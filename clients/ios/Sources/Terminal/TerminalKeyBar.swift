import KodosiDesign
import SwiftUI

struct TerminalKeyBar: View {
    let enabled: Bool
    let press: (TerminalKey) -> Void
    let actions: TerminalInputActions
    let menu: SessionMenu?

    var body: some View {
        ViewThatFits(in: .horizontal) {
            row(controls: TerminalKey.controls)
            row(controls: [.escape, .tab, .interrupt])
            row(controls: [.escape, .interrupt])
            row(controls: [.interrupt])
        }
        .accessibilityElement(children: .contain)
        .accessibilityLabel(Text("Terminal keys"))
        .accessibilityIdentifier("terminal.keys")
    }

    private func row(controls: [TerminalKey]) -> some View {
        let overflow = TerminalKey.controls.filter { !controls.contains($0) }
        return HStack(spacing: 0) {
            keys(controls)
            Spacer(minLength: 0)
            keys(TerminalKey.arrows)
            Spacer(minLength: 0)
            if overflow.isEmpty {
                TerminalActionCap(title: "Write a message", symbol: .compose, fills: true, action: actions.compose)
                    .accessibilityIdentifier("terminal.keys.compose")
                menu
            } else {
                more(overflow)
            }
            TerminalActionCap(title: "Hide keyboard", symbol: .hideKeyboard, fills: true, action: actions.hide)
                .accessibilityIdentifier("terminal.keys.hide")
        }
    }

    private func keys(_ group: [TerminalKey]) -> some View {
        ForEach(group) { key in
            TerminalKeyCap(key: key, fills: true) { press(key) }
                .disabled(!enabled)
        }
    }

    private func more(_ keys: [TerminalKey]) -> some View {
        Menu {
            Button("Write a message", action: actions.compose)
                .accessibilityIdentifier("terminal.keys.compose")
            Section {
                ForEach(keys) { key in
                    Button(key.title) { press(key) }
                        .accessibilityIdentifier("terminal.key.\(key.id)")
                }
            }
            .disabled(!enabled)
            menu?.actions
        } label: {
            Image(icon: .more)
                .font(.system(size: 14, weight: .semibold))
                .modifier(TerminalCapFace(highlighted: false, fills: true))
        }
        .menuStyle(.button)
        .buttonStyle(PressScaleStyle())
        .accessibilityLabel(Text("More"))
        .accessibilityIdentifier("terminal.keys.more")
    }
}

struct TerminalActionCap: View {
    let title: LocalizedStringKey
    let symbol: KodosiIcon
    var fills = false
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            Image(icon: symbol)
                .font(.system(size: 14, weight: .semibold))
                .modifier(TerminalCapFace(highlighted: false, fills: fills))
        }
        .buttonStyle(PressScaleStyle())
        .accessibilityLabel(Text(title))
    }
}

struct TerminalKeyCap: View {
    @Environment(\.theme) private var theme
    let key: TerminalKey
    var highlighted = false
    var fills = false
    let action: () -> Void

    var body: some View {
        let button = Button(action: action) {
            label.modifier(TerminalCapFace(highlighted: highlighted, fills: fills))
        }
        .buttonStyle(PressScaleStyle())
        .animation(theme.motion.spring, value: highlighted)
        .accessibilityLabel(Text(key.title))
        .accessibilityIdentifier("terminal.key.\(key.id)")
        if key == .interrupt {
            button.keyboardShortcut(".", modifiers: .command)
        } else {
            button
        }
    }

    @ContentBuilder
    private var label: some View {
        if let symbol = key.symbol {
            Image(icon: symbol)
                .font(.system(size: 14, weight: .semibold))
        } else if let cap = key.cap {
            Text(verbatim: cap)
                .font(.system(size: 13, weight: .semibold, design: .monospaced))
        }
    }
}

struct TerminalCapFace: ViewModifier {
    @Environment(\.theme) private var theme
    @Environment(\.isEnabled) private var isEnabled
    let highlighted: Bool
    var fills = false

    func body(content: Content) -> some View {
        let shape = RoundedRectangle(cornerRadius: Radius.sm, style: .continuous)
        let lit = highlighted && isEnabled
        let face = sized(content.foregroundStyle(isEnabled ? lit ? theme.colors.onAccent : theme.colors.ink : theme.colors.inkFaint))
            .background {
                BezelBackground(shape: shape, fill: lit ? theme.colors.accent : theme.buttonFace(), bezel: lit ? .solid : .quiet)
            }
        if fills {
            face.padding(.horizontal, 2).padding(.vertical, 4)
                .frame(minWidth: 44, idealWidth: 44, maxWidth: 60)
                .frame(height: 44)
                .contentShape(Rectangle())
        } else {
            face.touchTarget()
        }
    }

    @ContentBuilder
    private func sized(_ label: some View) -> some View {
        if fills {
            label
                .lineLimit(1)
                .minimumScaleFactor(0.75)
                .padding(.horizontal, 1)
                .frame(maxWidth: .infinity, maxHeight: .infinity)
        } else {
            label
                .frame(minWidth: 42, minHeight: 36)
                .padding(.horizontal, 4)
        }
    }
}
