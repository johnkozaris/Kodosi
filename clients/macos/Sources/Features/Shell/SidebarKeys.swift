import KodosiBridge
import KodosiDesign
import SwiftUI

struct NewSessionButton: View {
    @Environment(AppDependencies.self) private var deps
    @Environment(\.theme) private var theme
    @State private var hovered = false

    var body: some View {
        let shortcut = deps.settings.shortcuts.keys(for: .newTerminal).first?.label ?? ""
        Button { deps.openLauncher() } label: {
            ViewThatFits(in: .horizontal) {
                if !shortcut.isEmpty {
                    HStack(spacing: 7) {
                        Image(icon: .add).font(scaled: 12, weight: .bold)
                        Text("New").fixedSize()
                        Spacer(minLength: 6)
                        Text(verbatim: shortcut)
                            .appTextStyle(.caption)
                            .opacity(hovered ? 0.6 : 0)
                            .fixedSize()
                    }
                }
                HStack(spacing: 7) {
                    Image(icon: .add).font(scaled: 12, weight: .bold)
                    Text("New").fixedSize()
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                Image(icon: .add).font(scaled: 12, weight: .bold)
                    .frame(maxWidth: .infinity)
            }
            .frame(height: 34).contentShape(Rectangle())
        }
        .buttonStyle(.kodosi(.primary))
        .onHover { hovered = $0 }
        .animation(theme.motion.hover, value: hovered)
        .fold(FoldPart.newTerminal)
        .accessibilityIdentifier("sidebar.newSession")
    }
}

struct StageLayoutSwitch: View {
    @Environment(AppDependencies.self) private var deps

    private var layout: Binding<StageState.Layout> {
        Binding {
            deps.stage.layout
        } set: { mode in
            deps.workbench.section = .sessions
            deps.stage.setLayout(mode)
        }
    }

    var body: some View {
        SegmentedPill(selection: layout, options: [
            SegmentOption(value: .single, title: String(localized: "Single view"), symbol: .single),
            SegmentOption(value: .grid, title: String(localized: "Grid view"), symbol: .grid),
        ], symbolic: true, radius: Radius.md, segmentPadding: 10, identifier: "sidebar.layout")
    }
}

struct AccountCapsule: View {
    @Environment(AppDependencies.self) private var deps
    @Environment(\.theme) private var theme

    var body: some View {
        if let prompt = deps.signInPrompt {
            let approving = deps.account.userId != nil
            Button { deps.beginSignIn() } label: {
                HStack(spacing: 9) {
                    Image(icon: approving ? .shieldCheck : .person.fill)
                        .font(.system(size: 9, weight: .bold))
                        .frame(width: 20, height: 20)
                        .overlay {
                            Circle().strokeBorder(style: StrokeStyle(lineWidth: 1, dash: approving ? [] : [2.4, 2]))
                                .opacity(approving ? 0 : 0.55)
                        }
                    Text(prompt)
                    Spacer(minLength: 0)
                    if approving {
                        StatusSign(form: .hand)
                    }
                }
                .padding(.horizontal, -6).frame(height: 34)
            }
            .buttonStyle(.kodosi(.secondary))
            .disabled(deps.account.signingIn)
            .accessibilityIdentifier("header.signIn")
        } else {
            SelfKey(size: 24, room: 34, radius: Radius.md)
        }
    }
}
