import KodosiBridge
import KodosiDesign
import SwiftUI

/// Opens the canvas of a session, and says when something new is on it.
struct CanvasKey: View {
    @Environment(\.theme) private var theme
    let session: RuntimeSession
    let canvas: CanvasStore
    let identifier: String
    let open: () -> Void

    var body: some View {
        let news = canvas.hasNews(session)
        Button(action: open) {
            Image(icon: .canvas)
                .font(.system(size: 12, weight: .semibold))
                .foregroundStyle(theme.colors.inkMuted)
                .hop(when: news)
                .frame(width: 36, height: 28)
                .overlay(alignment: .topTrailing) {
                    if news {
                        BreathingDot(color: theme.colors.glowOrange, size: 6).offset(x: -3, y: 3).transition(AnyTransition.pop)
                    }
                }
                .wellCapsule()
                .touchTarget()
        }
        .buttonStyle(PressScaleStyle())
        .accessibilityLabel(Text("Canvas"))
        .accessibilityValue(news ? Text("Something new") : Text(verbatim: ""))
        .accessibilityIdentifier(identifier)
    }
}

/// What just arrived on a canvas that is not in view, as itself: its sheet and its name on a lifted capsule,
/// under the canvas key it came from. A press opens the canvas on it and a swipe sends it away. A computer's window
/// opens the canvas by itself.
struct CanvasBanner: View {
    @Environment(AppModel.self) private var model
    @Environment(\.theme) private var theme
    @Environment(\.accessibilityVoiceOverEnabled) private var voiceOver
    let session: RuntimeSession?
    /// The person sees the page that the canvas belongs to.
    let seen: Bool
    @Binding var open: Bool
    @State private var arrival: CanvasShown?

    private var sight: CanvasSight? {
        guard seen, let session else { return nil }
        return CanvasSight(session: session.id, canvas: session.canvas, open: open)
    }

    var body: some View {
        ZStack {
            if let arrival, let session, session.canvas?.shown(arrival.key) != nil {
                banner(arrival, in: session)
            }
        }
        .animation(theme.motion.spring, value: arrival)
        .task(id: arrival) {
            guard arrival != nil, !voiceOver else { return }
            try? await Task.sleep(for: .seconds(6))
            if !Task.isCancelled { arrival = nil }
        }
        .onChange(of: sight, initial: true) { _, sight in
            if let sight, let arrived = model.news(in: sight).arrived { arrival = arrived }
        }
        .onChange(of: session.map(model.canvas.watchingWindow) ?? false) { _, watching in
            if watching { open = true }
        }
        .onChange(of: open) { _, open in
            if open { arrival = nil }
        }
    }

    private func dismiss(from session: RuntimeSession) {
        model.canvas.closeCanvas(session.id)
        arrival = nil
    }

    private func banner(_ shown: CanvasShown, in session: RuntimeSession) -> some View {
        Button {
            model.canvas.open(shown, in: session)
            open = true
        } label: {
            HStack(spacing: 8) {
                if case let .item(item) = shown {
                    FileIcon(name: item.name, kind: item.kind, size: 20, missing: item.missing)
                } else {
                    Image(icon: shown.symbol).font(scaled: 12, weight: .semibold).foregroundStyle(theme.colors.inkMuted)
                }
                Text(shown.title)
                    .appTextStyle(.footnote)
                    .foregroundStyle(theme.colors.ink)
                    .lineLimit(1)
                    .truncationMode(.middle)
            }
            .padding(.leading, 11).padding(.trailing, 14).controlHeight(34)
            .raisedCapsule(fill: theme.colors.lifted, elevation: .floating)
            .touchTarget(Capsule())
        }
        .buttonStyle(PressScaleStyle())
        .simultaneousGesture(DragGesture(minimumDistance: 12).onEnded { _ in dismiss(from: session) })
        .accessibilityAction(named: Text("Close")) { dismiss(from: session) }
        .accessibilityIdentifier("terminal.canvasBanner")
        .frame(maxWidth: .infinity, alignment: .trailing)
        .transition(.scale(scale: 0.6, anchor: .topTrailing).combined(with: .opacity))
    }
}
