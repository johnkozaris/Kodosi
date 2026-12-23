import KodosiBridge
import SwiftUI

struct BrowserPartsLayer: View {
    @Environment(\.theme) private var theme
    @Environment(MyNotes.self) private var notes: MyNotes?
    let feed: BrowserFeed
    let answering: FocusState<Bool>.Binding
    let ask: CanvasAsk?
    @State private var size = CGSize.zero
    @State private var listSize = CGSize.zero

    var body: some View {
        ZStack(alignment: .topLeading) {
            #if os(iOS)
                if let menu = feed.window.menu {
                    Color.clear.contentShape(Rectangle())
                        .onTapGesture { feed.send(.choose(menu: menu.id, choice: nil)) }
                    list(menu)
                        .onGeometryChange(for: CGSize.self) { $0.size } action: { listSize = $0 }
                        .offset(place(menu))
                }
            #endif
            if let dialog = feed.window.dialog {
                BrowserPrompt(dialog: dialog, feed: feed, answering: answering)
                    .id(dialog.id)
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
            }
        }
        .onGeometryChange(for: CGSize.self) { $0.size } action: { size = $0 }
        .animation(theme.motion.snappy, value: feed.window.menu)
        .animation(theme.motion.snappy, value: feed.window.dialog?.id)
    }

    #if os(iOS)
        private func place(_ menu: BrowserWindow.Menu) -> CGSize {
            let margin: CGFloat = 8
            let point = feed.viewPoint(x: menu.x, y: menu.y, in: size) ?? CGPoint(x: size.width / 2, y: size.height / 2)
            let x = min(max(point.x, margin), max(margin, size.width - listSize.width - margin))
            let y = point.y + listSize.height + margin <= size.height ? point.y : max(margin, point.y - listSize.height)
            return CGSize(width: x, height: y)
        }

        private func list(_ menu: BrowserWindow.Menu) -> some View {
            SteadyScrollView {
                VStack(alignment: .leading, spacing: 1) {
                    ForEach(feed.rows(of: menu, ask: ask, notes: notes).enumerated(), id: \.offset) { _, row in
                        switch row {
                        case let .item(title, icon, enabled, chosen, run):
                            Button(action: run) { MenuRow(title: title, symbol: icon, selected: chosen) }
                                .buttonStyle(.plain)
                                .disabled(!enabled)
                        case .paste:
                            PasteButton(payloadType: String.self) { [feed] words in
                                Task { @MainActor in feed.paste(words.first, from: menu) }
                            }
                            .labelStyle(.titleAndIcon)
                            .buttonBorderShape(.roundedRectangle(radius: Radius.sm))
                            .tint(theme.colors.accent)
                            .padding(.horizontal, 4)
                            .frame(minHeight: 32)
                            .accessibilityIdentifier("canvas.browser.paste")
                        case .gap:
                            EmptyView()
                        }
                    }
                }
                .padding(6)
            }
            .frame(width: 240).frame(maxHeight: 320).fixedSize(horizontal: false, vertical: true)
            .background(RaisedBackground(shape: RoundedRectangle(cornerRadius: Radius.md, style: .continuous), fill: theme.colors.lifted, elevation: .lifted))
            .transition(.scale(scale: 0.96, anchor: .topLeading).combined(with: .opacity))
            .accessibilityIdentifier("canvas.browser.menu")
        }
    #endif
}

private struct BrowserPrompt: View {
    @Environment(\.theme) private var theme
    let dialog: BrowserWindow.Dialog
    let feed: BrowserFeed
    let answering: FocusState<Bool>.Binding
    @State private var typed: String

    init(dialog: BrowserWindow.Dialog, feed: BrowserFeed, answering: FocusState<Bool>.Binding) {
        self.dialog = dialog
        self.feed = feed
        self.answering = answering
        _typed = State(initialValue: dialog.text)
    }

    private var question: Text {
        // Chromium asks this one itself, in English.
        dialog.kind == .beforeunload ? Text("Leave this page? Your changes could be lost.", bundle: .module) : Text(verbatim: dialog.message)
    }

    private func reply(_ accept: Bool) {
        feed.send(.dialog(id: dialog.id, accept: accept, text: accept && dialog.kind == .prompt ? typed : nil))
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            if !dialog.origin.isEmpty {
                Text(verbatim: dialog.origin).appTextStyle(.footnote).fontWeight(.semibold)
                    .foregroundStyle(theme.colors.inkMuted).lineLimit(2).truncationMode(.middle)
            }
            SteadyScrollView {
                question.appTextStyle(.body).foregroundStyle(theme.colors.ink)
                    .frame(maxWidth: .infinity, alignment: .leading)
            }
            .frame(maxHeight: 180).fixedSize(horizontal: false, vertical: true)
            if dialog.kind == .prompt {
                TextField(String(localized: "Answer", bundle: .module), text: $typed)
                    .textFieldStyle(.plain).appTextStyle(.body).padding(.horizontal, 10).frame(height: 30).wellCapsule()
                    .focused(answering)
                    .onSubmit { reply(true) }
            }
            HStack(spacing: 8) {
                Spacer()
                if dialog.kind != .alert {
                    Button { reply(false) } label: { Text("Cancel", bundle: .module) }
                        .buttonStyle(.kodosi(.secondary))
                }
                Button { reply(true) } label: { Text("OK", bundle: .module) }
                    .buttonStyle(.kodosi(.primary))
            }
        }
        .padding(16).frame(maxWidth: 340)
        .background(RaisedBackground(shape: RoundedRectangle(cornerRadius: Radius.md, style: .continuous), fill: theme.colors.lifted, elevation: .lifted))
        .transition(.scale(scale: 0.96).combined(with: .opacity))
        .accessibilityIdentifier("canvas.browser.dialog")
    }
}
