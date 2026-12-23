import KodosiBridge
import KodosiDesign
import SwiftUI

struct CanvasPlace: Equatable {
    var open: String?
    var show: @MainActor (RuntimeSession, CanvasSection?) -> Void = { _, _ in }
    var hide: @MainActor () -> Void = {}

    static func == (lhs: Self, rhs: Self) -> Bool {
        lhs.open == rhs.open
    }
}

extension EnvironmentValues {
    @Entry var canvasPlace = CanvasPlace()
}

/// How the person arranged a canvas and its session.
struct CanvasArrangement {
    /// The canvas has the whole place, and its session shows small above it.
    var wide = false
    var width: CGFloat?
}

struct CanvasPair {
    static let narrowest: CGFloat = 380

    let panel: CGFloat
    let narrow: Bool

    init(width: CGFloat, chosen: CGFloat?) {
        narrow = width < Self.narrowest * 2
        let most = max(Self.narrowest, width - Self.narrowest)
        panel = min(max(chosen ?? width / 2, Self.narrowest), most)
    }

    static func zoom(tile: CGSize, stage: CGSize) -> CGFloat {
        guard tile.width > 0, tile.height > 0 else { return 1 }
        return min(0.45, 320 / tile.width, stage.width * 0.28 / tile.width, stage.height * 0.4 / tile.height)
    }
}

struct CanvasStage<Terminal: View>: View {
    static var corner: CGFloat {
        16
    }

    @Environment(\.theme) private var theme
    @Environment(\.tileRadius) private var radius
    let canvas: RuntimeSession?
    let look: TerminalLook
    @Binding var arrangement: CanvasArrangement
    var tab: CGRect?
    var always = false
    var chat = false
    var isFocused = false
    var projectEmbedded = false
    let hide: () -> Void
    let terminal: Terminal

    init(canvas: RuntimeSession?, look: TerminalLook, arrangement: Binding<CanvasArrangement>,
         tab: CGRect? = nil, always: Bool = false, chat: Bool = false, isFocused: Bool = false, projectEmbedded: Bool = false,
         hide: @escaping () -> Void, @ContentBuilder terminal: () -> Terminal)
    {
        self.canvas = canvas
        self.look = look
        _arrangement = arrangement
        self.tab = tab
        self.always = always
        self.chat = chat
        self.isFocused = isFocused
        self.projectEmbedded = projectEmbedded
        self.hide = hide
        self.terminal = terminal()
    }

    var body: some View {
        GeometryReader { geometry in
            let size = geometry.size
            let pair = CanvasPair(width: size.width, chosen: arrangement.width)
            let open = canvas != nil
            let beside = open && !pair.narrow
            let zoomed = open && (arrangement.wide || pair.narrow)
            let tile = CGSize(width: beside ? size.width - pair.panel : size.width, height: size.height)
            let zoom = CanvasPair.zoom(tile: tile, stage: size)
            let seam = size.width - pair.panel
            let targetDepth: CGFloat = beside && !zoomed ? CanvasBody.waist : 0
            ZStack(alignment: .trailing) {
                if open || always {
                    CanvasBody(look: look, seam: seam, depth: targetDepth, radius: radius, tab: tab,
                               chatEnd: chat && !zoomed ? (beside ? seam : size.width) : nil)
                        .animation(theme.motion.snappy, value: targetDepth)
                }
                terminal
                    .environment(\.terminalJoined, open || always)
                    .transformEnvironment(\.terminalInteractionEnabled) { $0 = $0 && !zoomed }
                    .modifier(ZoomedOut(away: zoomed, look: look, zoom: zoom, radius: radius,
                                        offset: CGSize(width: size.width - Self.corner - tile.width, height: -Self.corner),
                                        name: canvas?.name ?? "", chat: chat, narrow: pair.narrow,
                                        grow: pair.narrow ? hide : { arrangement.wide = false }))
                    .padding(.trailing, beside ? pair.panel : 0)
                    .transaction(value: open) { $0.animation = nil }
                    .transaction(value: arrangement.wide) { $0.animation = nil }
                    .zIndex(open ? 2 : 0)
                if let canvas {
                    CanvasPanel(session: canvas, look: look, wide: zoomed, isFocused: isFocused, projectEmbedded: projectEmbedded,
                                widen: pair.narrow ? nil : { arrangement.wide = $0 }, hide: hide)
                        .frame(width: zoomed ? nil : pair.panel)
                        .id(canvas.id)
                        .zIndex(1)
                }
                if beside, !zoomed {
                    CanvasHandle(look: look, width: $arrangement.width, current: pair.panel,
                                 widest: max(CanvasPair.narrowest, size.width - CanvasPair.narrowest))
                    {
                        arrangement.wide = true
                    }
                    .padding(.trailing, pair.panel - CanvasHandle.reach / 2)
                    .zIndex(3)
                }
            }
        }
        .onChange(of: arrangement.wide) { _, wide in
            if wide {
                NSApp.keyWindow?.makeFirstResponder(nil)
            }
        }
    }
}

private struct ZoomedOut: ViewModifier {
    @Environment(\.theme) private var theme
    let away: Bool
    let look: TerminalLook
    let zoom: CGFloat
    let radius: CGFloat
    let offset: CGSize
    let name: String
    let chat: Bool
    let narrow: Bool
    let grow: () -> Void
    @State private var hovered = false

    func body(content: Content) -> some View {
        let lift = hovered && away ? 1.035 : 1
        content
            .allowsHitTesting(!away)
            .accessibilityHidden(away)
            .background {
                if away {
                    CanvasBody(look: look, seam: .greatestFiniteMagnitude, depth: 0, radius: radius,
                               chatEnd: chat ? .greatestFiniteMagnitude : nil)
                }
            }
            .overlay {
                if away {
                    Button(action: grow) { Color.clear.contentShape(RoundedRectangle(cornerRadius: radius)) }
                        .buttonStyle(.plain)
                        .onHover { hovered = $0 }
                        .help(narrow ? Text("Hide canvas") : Text("Side by side"))
                        .accessibilityLabel(Text(name))
                        .accessibilityHint(narrow ? Text("Hide canvas") : Text("Shows the session beside its canvas"))
                        .accessibilityIdentifier("canvas.terminal")
                }
            }
            .scaleEffect((away ? zoom : 1) * lift, anchor: .bottomTrailing)
            .offset(away ? offset : .zero)
            .animation(theme.motion.hover, value: hovered)
    }
}

struct CanvasHandle: View {
    static let reach: CGFloat = 12

    @Environment(\.theme) private var theme
    let look: TerminalLook
    @Binding var width: CGFloat?
    let current: CGFloat
    let widest: CGFloat
    let widen: () -> Void
    @State private var start: CGFloat?
    @State private var hovered = false

    var body: some View {
        Capsule().fill(AppTheme(look: look).colors.inkFaint.opacity(hovered || start != nil ? 0.7 : 0))
            .frame(width: 3, height: 34)
            .frame(width: Self.reach).frame(maxHeight: .infinity)
            .padding(.top, CanvasBody.band)
            .contentShape(Rectangle())
            .pointerStyle(.columnResize)
            .onHover { hovered = $0 }
            .animation(theme.motion.hover, value: hovered)
            .gesture(DragGesture(minimumDistance: 1, coordinateSpace: .global).onChanged { value in
                let from = start ?? current
                start = from
                width = min(max(from - value.translation.width, CanvasPair.narrowest), widest)
            }.onEnded { _ in start = nil })
            .onTapGesture(count: 2, perform: widen)
            .accessibilityHidden(true)
    }
}
