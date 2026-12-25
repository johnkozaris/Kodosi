import KodosiBridge
import KodosiDesign
import KodosiTerminalSessions
import SwiftUI

/// What the keys and the message box can do with the keyboard.
struct TerminalInputActions {
    let type: () -> Void
    let compose: () -> Void
    let hide: () -> Void
}

struct TerminalControls: View {
    @Environment(\.theme) private var theme
    @Bindable var controller: SessionController
    let session: RuntimeSession
    let input: TerminalInput
    let compact: Bool
    var composing: FocusState<Bool>.Binding

    /// The bar over the session has its menu, as long as it shows.
    private var menu: SessionMenu? {
        input.showsHeader(compact: compact) ? nil : SessionMenu(controller: controller, session: session, capped: true)
    }

    private var actions: TerminalInputActions {
        TerminalInputActions(
            type: {
                controller.keyboard.type()
                composing.wrappedValue = false
            },
            compose: { controller.keyboard.compose() },
            hide: {
                controller.keyboard.hide()
                composing.wrappedValue = false
                UIApplication.shared.sendAction(#selector(UIResponder.resignFirstResponder), to: nil, from: nil, for: nil)
            },
        )
    }

    private var note: String? {
        controller.live?.inputError
    }

    private var parts: Set<TerminalControlPart> {
        var parts: Set<TerminalControlPart> = [input.showsKeys ? .keys : .composer]
        if input.showsAsk, session.needsUser || session.offersContinue {
            parts.insert(.ask)
        }
        if note != nil {
            parts.insert(.note)
        }
        return parts
    }

    var body: some View {
        let parts = parts
        let margin: CGFloat = compact ? 8 : 12
        TerminalControlsColumn(shown: parts, spacing: 8) {
            if parts.contains(.ask) {
                TerminalAsk(session: session, answers: controller.canType, press: controller.press, goOn: controller.goOn)
                    .padding(.horizontal, margin)
                    .layoutValue(key: TerminalControlPart.self, value: .ask)
                    .transition(.move(edge: .bottom).combined(with: .opacity))
            }
            if let note {
                CautionNote(message: note, identifier: "terminal.inputNote", dismiss: controller.dismissInputNote)
                    .padding(.horizontal, margin)
                    .layoutValue(key: TerminalControlPart.self, value: .note)
                    .transition(.opacity)
            }
            if parts.contains(.keys) {
                TerminalKeyBar(enabled: controller.canType, press: controller.press, actions: actions, menu: menu)
                    .padding(.horizontal, 3)
                    .layoutValue(key: TerminalControlPart.self, value: .keys)
                    .transition(.opacity.animation(theme.motion.fade))
            } else {
                TerminalComposer(
                    controller: controller, session: session, compact: compact, composing: composing, actions: actions,
                    focusesOnAppear: input == .composing,
                )
                .padding(.horizontal, margin)
                .layoutValue(key: TerminalControlPart.self, value: .composer)
                .transition(.opacity.animation(theme.motion.fade))
            }
        }
        .padding(.top, input == .reading ? 8 : 4)
        .padding(.bottom, input == .reading && !compact ? 8 : 4)
        .animation(theme.motion.spring, value: session.needsUser)
        .animation(theme.motion.spring, value: session.offersContinue)
        .animation(theme.motion.soft, value: note)
        .animation(theme.motion.soft, value: input)
    }
}

private nonisolated enum TerminalControlPart: LayoutValueKey {
    case ask, note, keys, composer

    static let defaultValue = TerminalControlPart.composer
}

private nonisolated struct TerminalControlsColumn: Layout {
    let shown: Set<TerminalControlPart>
    let spacing: CGFloat

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache _: inout ()) -> CGSize {
        let sizes = subviews.filter { shown.contains($0[TerminalControlPart.self]) }
            .map { $0.sizeThatFits(ProposedViewSize(width: proposal.width, height: nil)) }
        let height = sizes.map(\.height).reduce(0, +) + spacing * CGFloat(max(0, sizes.count - 1))
        return CGSize(width: proposal.width ?? sizes.map(\.width).max() ?? 0, height: height)
    }

    func placeSubviews(in bounds: CGRect, proposal _: ProposedViewSize, subviews: Subviews, cache _: inout ()) {
        var base = bounds.maxY
        for subview in subviews.reversed() {
            let part = subview[TerminalControlPart.self]
            let height = subview.sizeThatFits(ProposedViewSize(width: bounds.width, height: nil)).height
            let bottom = part == .keys || part == .composer ? bounds.maxY : base
            subview.place(at: CGPoint(x: bounds.minX, y: bottom), anchor: .bottomLeading,
                          proposal: ProposedViewSize(width: bounds.width, height: height))
            if shown.contains(part) {
                base = bottom - height - spacing
            }
        }
    }
}

private struct TerminalAsk: View {
    @Environment(\.theme) private var theme
    let session: RuntimeSession
    let answers: Bool
    let press: (TerminalKey) -> Void
    let goOn: () -> Void

    var body: some View {
        if session.needsUser {
            asking
        } else {
            stopped
        }
    }

    private var stopped: some View {
        HStack(spacing: 10) {
            Text("Stopped").appTextStyle(.footnote).foregroundStyle(theme.colors.inkMuted)
            Spacer(minLength: 0)
            Button(action: goOn) {
                Text("Continue").appTextStyle(.footnote).fontWeight(.semibold)
                    .modifier(TerminalCapFace(highlighted: true))
            }
            .buttonStyle(PressScaleStyle())
            .disabled(!answers)
            .accessibilityIdentifier("terminal.continue")
        }
        .padding(.leading, 12).padding(.trailing, 6).padding(.vertical, 6)
        .raised(Radius.lg, fill: theme.colors.raised)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("terminal.stopped")
    }

    private var asking: some View {
        let sign = session.sign ?? .hand
        return HStack(spacing: 10) {
            HStack(alignment: .firstTextBaseline, spacing: 10) {
                StatusSign(form: sign, size: 13)
                Text(session.programStatus?.caption ?? sign.label)
                    .appTextStyle(.footnote)
                    .foregroundStyle(theme.colors.ink)
                    .lineLimit(2)
            }
            .accessibilityElement(children: .combine)
            Spacer(minLength: 0)
            if answers {
                HStack(spacing: 6) {
                    ForEach(TerminalKey.answers) { key in
                        TerminalKeyCap(key: key, highlighted: true) { press(key) }
                    }
                }
            }
        }
        .padding(.leading, 12)
        .padding(.trailing, answers ? 6 : 12)
        .padding(.vertical, answers ? 6 : 8)
        .raised(Radius.lg, fill: theme.colors.accentSoft)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("terminal.ask")
    }
}
