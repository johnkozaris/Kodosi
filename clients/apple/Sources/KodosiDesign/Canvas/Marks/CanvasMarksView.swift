import KodosiBridge
import SwiftUI

extension View {
    /// Lays what people marked over a thing of the canvas while its marks are open, and opens them where somebody draws.
    /// They wait until it is `ready` for a picture. `typing` says that the person writes in it now.
    func marked(_ thing: MarkedThing, by camera: any MarksCamera, ready: Bool = true, typing: Bool = false) -> some View {
        modifier(MarksCover(thing: thing, camera: camera, ready: ready, typing: typing))
    }
}

private struct MarksCover: ViewModifier {
    private struct Sight: Equatable {
        let marks: CanvasMarks?
        let open: Bool
        let typing: Bool
        let onScreen: Bool
    }

    @Environment(\.onScreen) private var onScreen
    let thing: MarkedThing
    let camera: any MarksCamera
    let ready: Bool
    let typing: Bool

    func body(content: Content) -> some View {
        let (key, session) = (thing.shown.key, thing.session.id)
        let open = thing.pages.isOpen(key, in: session)
        let marks = thing.session.canvas?.marks(on: key)
        content
            .allowsHitTesting(!open)
            .accessibilityHidden(open)
            .overlay {
                if open, ready {
                    GeometryReader { MarksView(thing: thing, camera: camera, left: $0.safeAreaInsets.leading) }
                }
            }
            // The words of the marks bring up the keyboard of a phone. Nothing here gets smaller for it.
            .ignoresSafeArea(open ? .keyboard : [], edges: .bottom)
            .onChange(of: Sight(marks: marks, open: open, typing: typing, onScreen: onScreen), initial: true) {
                if onScreen, !open, thing.session.canAsk, thing.store.look(at: session, typing: typing) {
                    thing.pages.open(key, in: session, asked: false)
                }
            }
            .onDisappear { thing.pages.leave(key, in: session) }
    }
}

/// The page of the marks. What it covers stays in sight until there is something to see on it.
private struct MarksView: View {
    @Environment(\.theme) private var theme
    @Environment(\.onScreen) private var onScreen
    private var dress = PageDress()
    let thing: MarkedThing
    let camera: any MarksCamera
    /// So far from the edge of the screen the thing begins: an iPhone on its side keeps it off the round corners.
    let left: CGFloat
    @State private var page: MarksPage?
    @State private var top: CGFloat = 0

    init(thing: MarkedThing, camera: any MarksCamera, left: CGFloat) {
        self.thing = thing
        self.camera = camera
        self.left = left
    }

    var body: some View {
        ZStack {
            if let page {
                HostedPageView(page: page, takesInput: page.ready, asked: page.asked)
                    .apart()
                    .background(theme.colors.sheet, ignoresSafeAreaEdges: [])
                    .opacity(page.ready ? 1 : 0)
                    .padding(.top, top)
                    .onChange(of: page.words.restored) { page.write() }
            }
        }
        .task {
            top = await camera.top()
            guard !Task.isCancelled else { return }
            page = thing.pages.enter(thing) { MarksPage(thing, camera: camera, look: dress.look, scale: dress.scale) }
            page?.left = left
            page?.watch(onScreen)
        }
        .onDisappear { page?.watch(false) }
        .onChange(of: onScreen) { _, onScreen in page?.watch(onScreen) }
        .onChange(of: dress.look) { _, look in page?.restyle(look) }
        .onChange(of: dress.scale) { _, scale in page?.rescale(scale) }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("canvas.marks")
    }
}

private extension View {
    /// Keeps a web view in its place to the point. On a phone SwiftUI lays it under the edges of the screen or tells it of
    /// them where it ends before them.
    func apart() -> some View {
        #if os(iOS)
            Apart(content: self)
        #else
            self
        #endif
    }
}

#if os(iOS)
    private struct Apart<Content: View>: UIViewControllerRepresentable {
        let content: Content

        func makeUIViewController(context _: Context) -> UIHostingController<AnyView> {
            let controller = UIHostingController(rootView: AnyView(EmptyView()))
            controller.safeAreaRegions = []
            controller.view.backgroundColor = .clear
            return controller
        }

        func updateUIViewController(_ controller: UIHostingController<AnyView>, context: Context) {
            controller.rootView = AnyView(content.environment(\.self, context.environment))
        }
    }
#endif

/// The switch for the marks on what a canvas shows. It is lit while they are open, and has a dot while they wait.
public struct CanvasMarksKey: View {
    #if os(iOS)
        private static let height: CGFloat = 32
        @Environment(\.horizontalSizeClass) private var width
    #endif

    @Environment(\.theme) private var theme
    @AppStorage(DocumentViewers.storageKey) private var viewers = DocumentViewers()
    private let session: RuntimeSession
    private let store: CanvasStore
    private let pages: CanvasMarksPages

    public init(session: RuntimeSession, store: CanvasStore, pages: CanvasMarksPages) {
        self.session = session
        self.store = store
        self.pages = pages
    }

    public var body: some View {
        let open = pages.isOpen(on: session.id)
        // Marks that are open can always be put away, also without a connection.
        if let shown = store.current(session), open || store.takesMarks(session, viewers: viewers) {
            let waits = !open && session.canvas?.marks(on: shown.key) != nil
            key(open: open) { pages.press(shown.key, in: session.id) }
                .overlay(alignment: .topTrailing) {
                    if waits { NewDot(color: theme.colors.glowOrange, size: 6).transition(AnyTransition.pop) }
                }
                .animation(theme.motion.snappy, value: waits)
                .accessibilityHint(waits ? Text("There are marks on this", bundle: .module) : Text(verbatim: ""))
                .accessibilityAddTraits(open ? [.isToggle, .isSelected] : .isToggle)
        }
    }

    #if os(iOS)
        private func key(open: Bool, press: @escaping () -> Void) -> some View {
            Button(action: press) { face(named: width == .regular, open: open) }
                .buttonStyle(PressScaleStyle())
                .tip(Text("Mark up", bundle: .module))
                .accessibilityLabel(Text("Mark up", bundle: .module))
                .accessibilityIdentifier("canvas.markup")
        }

        private func face(named: Bool, open: Bool) -> some View {
            HStack(spacing: 5) {
                Image(icon: .edit).font(.system(size: Self.height * 0.42, weight: .semibold))
                if named { Text("Mark up", bundle: .module).appTextStyle(.footnote).fontWeight(.medium).lineLimit(1).fixedSize() }
            }
            .foregroundStyle(open ? theme.colors.accentStrong : theme.colors.inkMuted)
            .padding(.horizontal, named ? 10 : 0)
            .frame(minWidth: Self.height - 4).frame(height: Self.height - 4)
            .background {
                if open { RaisedBackground(shape: Capsule(), fill: theme.colors.raised, elevation: .resting).transition(.opacity) }
            }
            .padding(2)
            .wellCapsule()
            .touchTarget(Capsule())
            .animation(theme.motion.snappy, value: open)
        }
    #else
        private func key(open: Bool, press: @escaping () -> Void) -> some View {
            IconButton(title: "Mark up", bundle: .module, symbol: .edit, identifier: "canvas.markup", size: 26, active: open, action: press)
        }
    #endif
}

public extension CanvasStore {
    /// A person can draw on what the canvas shows, for the agent that works there or for Dosi.
    func takesMarks(_ session: RuntimeSession, viewers: DocumentViewers) -> Bool {
        session.canAsk && !showsShelf(session.id) && current(session)?.takesMarks(opens: viewers.shows) == true
    }
}
