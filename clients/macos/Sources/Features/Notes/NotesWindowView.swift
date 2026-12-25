import AppKit
import KodosiApp
import KodosiBridge
import KodosiDesign
import KodosiLinks
import SwiftUI

struct NotesWindowView: View {
    private static let keysHeight: CGFloat = 32
    private static let windowButtonsWidth: CGFloat = 78

    @Environment(AppDependencies.self) private var deps
    @Environment(\.theme) private var theme
    @Environment(\.appearsActive) private var appearsActive
    @State private var pinWidth: CGFloat = 0

    var body: some View {
        let pinned = deps.settings.notesKeepOnTop
        ZStack {
            NotesGround()
            VStack(spacing: 0) {
                HStack(spacing: 0) {
                    Color.clear.titleBarGap()
                    NotesPin(pinned: pinned) { deps.settings.notesKeepOnTop.toggle() }
                        .onGeometryChange(for: CGFloat.self) { $0.size.width } action: { pinWidth = $0 }
                        .padding(.trailing, 8)
                }
                .frame(height: Self.keysHeight)
                .overlay {
                    Text("Notes")
                        .appTextStyle(.subhead)
                        .foregroundStyle(appearsActive ? theme.colors.ink : theme.colors.inkFaint)
                        .lineLimit(1)
                        .padding(.horizontal, max(Self.windowButtonsWidth, pinWidth + 16))
                        .allowsHitTesting(false)
                        .accessibilityHidden(true)
                }
                if deps.notes.notebook != nil {
                    NotesView(
                        notes: deps.notes,
                        openChat: openChat,
                        onNewSession: {
                            guard deps.canPerform(.newTerminal), deps.notes.raised else { return }
                            deps.perform(.newTerminal)
                        },
                        onShare: shareNative,
                        onOpenUrl: ExternalOpen.open,
                    )
                    .onAppear { deps.notes.raise() }
                    .onDisappear { deps.notes.lower() }
                }
            }
            .frame(maxHeight: .infinity, alignment: .top)
            if deps.windows.question == .notes {
                theme.dim
                    .accessibilityHidden(true)
                    .transition(.opacity)
            }
        }
        .ignoresSafeArea()
        .kodosiPopoverLayer()
        .titleBarDrag()
        .frame(minWidth: 380, minHeight: 460)
        .animation(theme.motion.fade, value: deps.windows.question == .notes)
        .onChange(of: pinned, initial: true) { _, pinned in
            guard let window = AppWindow.notes.window else { return }
            window.level = pinned ? .floating : .normal
            guard !window.styleMask.contains(.fullScreen) else { return }
            if pinned {
                window.collectionBehavior.remove(.fullScreenPrimary)
                window.collectionBehavior.formUnion([.fullScreenAuxiliary, .moveToActiveSpace])
            } else {
                window.collectionBehavior.subtract([.fullScreenAuxiliary, .moveToActiveSpace])
                window.collectionBehavior.insert(.fullScreenPrimary)
            }
        }
    }

    private func openChat(of session: String?, draft: NotesDraft?) -> Bool {
        guard deps.notes.raised else { return false }
        let opened = deps.openChat(of: session, draft: draft) { session in
            if let session { return deps.opener.open(session.id, inProject: session.projectId) }
            deps.workbench.askDosi()
            return true
        }
        if opened { deps.windows.showMain() }
        return opened
    }

    private func shareNative(_ text: String) {
        guard let view = AppWindow.notes.window?.contentView else { return }
        let picker = NSSharingServicePicker(items: [text])
        let anchor = NSRect(x: max(12, view.bounds.maxX - 96), y: max(12, view.bounds.maxY - 64), width: 1, height: 1)
        picker.show(relativeTo: anchor, of: view, preferredEdge: .minY)
    }
}

private struct NotesPin: View {
    @Environment(\.theme) private var theme
    let pinned: Bool
    let toggle: () -> Void

    var body: some View {
        ZStack(alignment: .trailing) {
            if pinned {
                Button(action: toggle) {
                    Label("On top", icon: .pin.fill).labelStyle(.titleAndIcon)
                }
                .buttonStyle(.kodosi(.tinted, size: .small))
                .tip("Keep on top")
                .accessibilityLabel(Text("Keep on top"))
                .accessibilityAddTraits([.isToggle, .isSelected])
                .accessibilityIdentifier("notes.pin")
                .transition(.opacity)
            } else {
                IconButton(title: "Keep on top", symbol: .pin, identifier: "notes.pin", action: toggle)
                    .accessibilityAddTraits(.isToggle)
                    .transition(.opacity)
            }
        }
        .animation(theme.motion.fade, value: pinned)
    }
}
