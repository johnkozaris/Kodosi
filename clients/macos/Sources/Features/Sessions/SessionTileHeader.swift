import KodosiBridge
import KodosiDesign
import SwiftUI

@MainActor
@Observable
final class TileHover {
    var inside = false
}

@MainActor
private extension CanvasPlace {
    func showChanges(of session: RuntimeSession, using deps: AppDependencies) {
        show(session, .files)
        deps.sessions.showChanges(session)
    }
}

struct SessionTileHeader: View {
    static let height: CGFloat = 38

    @Environment(AppDependencies.self) private var deps
    @Environment(\.theme) private var theme
    @Environment(\.canvasPlace) private var canvasPlace
    let session: RuntimeSession
    let isFocused: Bool
    let projectEmbedded: Bool
    let inTitleBar: Bool
    let hover: TileHover
    let lit: Bool
    let viewers: [AvatarStack.Person]
    let fill: Color
    let isClosing: Bool
    @Binding var renaming: Bool
    var find: (() -> Void)?
    let select: () -> Void
    let close: () -> Void

    private var showsActions: Bool {
        hover.inside || lit
    }

    private var stageId: String {
        AccessibilityIdentifier.stageSession(session.id)
    }

    private var canvasOpen: Bool {
        canvasPlace.open == session.id
    }

    private var draggable: Bool {
        !projectEmbedded && !renaming
    }

    var body: some View {
        GeometryReader { room in
            header(compact: room.size.width < theme.scaled(520))
        }
        .frame(height: Self.height)
    }

    private func header(compact: Bool) -> some View {
        HStack(spacing: compact ? 6 : 9) {
            if projectEmbedded {
                SessionLocation(host: session.hostLabel, system: deps.hostSystem(session.hostDeviceId), glyph: .folder, name: session.folderName)
                    .help(session.workingDir ?? session.hostLabel)
                    .frame(maxHeight: .infinity)
                    .contentShape(Rectangle()).onTapGesture(perform: select)
                    .layoutPriority(1)
                if session.canSwitchFace {
                    SessionFaceSwitch(face: face, identifier: "\(stageId).face").transition(AnyTransition.pop)
                }
                if !compact, session.activity != nil || session.progress != nil {
                    HeaderActivity(session: session)
                        .frame(maxHeight: .infinity)
                        .contentShape(Rectangle()).onTapGesture(perform: select)
                }
            } else {
                HStack(spacing: 9) {
                    AgentMark(session: session, size: 20, activity: session.mark(rested: .awake))
                    SessionName(session: session, renaming: $renaming, select: select, identifier: "\(stageId).name")
                }
                .sessionHeaderHandle(session, draggable: draggable, select: select)
                .layoutPriority(3)
                if session.canSwitchFace {
                    SessionFaceSwitch(face: face, identifier: "\(stageId).face").transition(AnyTransition.pop)
                }
                if !compact, session.activity != nil || session.progress != nil {
                    HeaderActivity(session: session)
                        .sessionHeaderHandle(session, draggable: draggable, select: select)
                }
                if !compact, session.workingHelpers > 0 {
                    HelperMarks(session: session)
                        .sessionHeaderHandle(session, draggable: draggable, select: select)
                        .transition(AnyTransition.pop)
                }
                if let sign = session.sign {
                    StatusSign(form: sign)
                        .sessionHeaderHandle(session, draggable: draggable, select: select)
                        .transition(AnyTransition.pop)
                }
                if !compact, let place = session.place {
                    SessionLocation(host: session.kind == .remote ? session.hostLabel : nil, system: deps.hostSystem(session.hostDeviceId), glyph: PlaceGlyph.symbol(for: place.kind), name: place.name)
                        .help(session.placeLabel ?? session.hostLabel)
                        .sessionHeaderHandle(session, draggable: draggable, select: select)
                        .layoutPriority(1)
                } else if !compact, session.kind == .remote {
                    SessionLocation(host: session.hostLabel, system: deps.hostSystem(session.hostDeviceId), glyph: .folder, name: nil)
                        .sessionHeaderHandle(session, draggable: draggable, select: select)
                        .layoutPriority(1)
                }
            }
            if !compact, let changes = session.changes {
                BranchChangesKey(changes: changes) { canvasPlace.showChanges(of: session, using: deps) }
                    .accessibilityIdentifier("\(stageId).changes")
            }
            if inTitleBar {
                Color.clear.frame(minWidth: 4, maxWidth: .infinity).titleBarGap().layoutPriority(-1)
            } else {
                Color.clear.frame(minWidth: 4, maxWidth: .infinity)
                    .sessionHeaderHandle(session, draggable: draggable, select: select)
                    .layoutPriority(-1)
            }
            if deps.dosi.status.on, let (item, question) = deps.dosi.question(forTerminal: session) {
                DosiKeys(sessionId: session.id, item: item, question: question).layoutPriority(2).transition(AnyTransition.pop)
            }
            if session.offersContinue {
                Button("Continue") { deps.sessions.continueTask(session) }
                    .buttonStyle(.kodosi(.secondary, size: .small))
                    .accessibilityIdentifier("\(stageId).continue")
                    .transition(AnyTransition.pop)
            }
            status
            if !viewers.isEmpty {
                AvatarStack(people: viewers, size: 20, limit: compact ? 0 : 3, ring: fill)
                    .help(String(localized: "Here now: \(viewers.map(\.name).joined(separator: ", "))"))
            }
            if !canvasOpen {
                SessionTileTrailingControls(
                    session: session, isFocused: isFocused, projectEmbedded: projectEmbedded,
                    showsActions: showsActions, isClosing: isClosing, compact: compact, find: find, close: close,
                )
            }
        }
        .padding(.leading, 11).padding(.trailing, canvasOpen ? 10 + CanvasBody.clearance : 6)
    }

    private var face: Binding<SessionFace> {
        Binding {
            session.shownFace
        } set: { face in
            select()
            deps.sessions.pick(face, of: session.id)
        }
    }

    @ContentBuilder
    private var status: some View {
        if session.unreachable, session.isConnected {
            Text("Offline").appTextStyle(.caption).foregroundStyle(theme.colors.caution).lineLimit(1)
                .accessibilityIdentifier("\(stageId).unreachable")
            Button("Try again") { deps.account.retryConnection() }
                .buttonStyle(.kodosi(.ghost, size: .small))
                .resting(!showsActions)
                .accessibilityIdentifier("\(stageId).unreachable.retry")
        } else {
            if session.kind == .remote, session.isConnected, session.status == .offline {
                let power = deps.power[session.hostDeviceId]
                Text(power?.problem ?? session.statusLabel).appTextStyle(.caption).foregroundStyle(theme.colors.caution).lineLimit(1)
                    .help(power?.problem ?? "")
                    .accessibilityIdentifier("\(stageId).offline")
                if power?.checkLocalNetwork == true {
                    IconButton(title: "Open System Settings", symbol: .settings, identifier: "\(stageId).offline.localNetwork", size: 24) {
                        Privacy.open(.localNetwork)
                    }
                }
                if let power, power.away == .asleep {
                    Button(power.canWake ? "Wake" : "Waking…") { deps.power.wake(power.deviceId) }
                        .buttonStyle(.kodosi(.ghost, size: .small))
                        .disabled(!power.canWake)
                        .resting(!showsActions)
                        .accessibilityIdentifier("\(stageId).offline.wake")
                }
            }
            if session.kind == .remote, session.isConnected, let notice = session.message {
                Text(notice).appTextStyle(.caption).foregroundStyle(theme.colors.caution).lineLimit(1)
                    .accessibilityIdentifier("\(stageId).notice")
            }
        }
    }
}

/// The end of a session's header and of its open canvas's header: the canvas key, and the session's menu and
/// Close. Beside a closed canvas the short switch says what the canvas holds.
struct SessionTileTrailingControls: View {
    @Environment(AppDependencies.self) private var deps
    @Environment(\.theme) private var theme
    @Environment(\.canvasPlace) private var canvasPlace
    let session: RuntimeSession
    let isFocused: Bool
    let projectEmbedded: Bool
    let showsActions: Bool
    let isClosing: Bool
    var compact = false
    /// The open canvas covers the session.
    var canvasWide = false
    /// Gives the canvas the session's room or takes it back, where the stage holds both.
    var widen: ((Bool) -> Void)?
    var find: (() -> Void)?
    let close: () -> Void

    private var stageId: String {
        AccessibilityIdentifier.stageSession(session.id)
    }

    private var canvasOpen: Bool {
        canvasPlace.open == session.id
    }

    private var hasCanvas: Bool {
        !(session.canvas?.sections.isEmpty ?? true)
    }

    var body: some View {
        HStack(spacing: 6) {
            if hasCanvas, !canvasOpen, !compact {
                CanvasSwitch(session: session, store: deps.canvas, chosen: nil, identifier: "\(stageId).canvas") { section in
                    canvasPlace.show(session, section)
                }
                .transition(AnyTransition.pop)
            }
            IconButton(
                title: canvasOpen ? "Hide canvas" : "Canvas",
                symbol: canvasOpen ? .canvas.fill : .canvas,
                identifier: canvasOpen ? "canvas.hide" : "\(stageId).canvasToggle",
                size: 26, active: canvasOpen,
            ) {
                if canvasOpen {
                    canvasPlace.hide()
                } else {
                    canvasPlace.show(session, nil)
                }
            }
            Rectangle()
                .fill(theme.colors.hairline.opacity(0.8))
                .frame(width: 1, height: 14)
            HStack(spacing: 0) {
                SessionActions(session: session, stageId: stageId, isFocused: isFocused, projectEmbedded: projectEmbedded,
                               canvasWide: canvasWide, widen: widen, find: find)
                IconButton(title: "Close session", symbol: .close, identifier: "\(stageId).close", size: 26, destructive: true, action: close)
                    .disabled(!session.canClose || isClosing)
            }
            .resting(!showsActions)
        }
        .animation(theme.motion.snappy, value: hasCanvas)
    }
}

extension View {
    /// The keys of a tile you are not working in stand back.
    func resting(_ rests: Bool) -> some View {
        opacity(rests ? 0.6 : 1)
    }
}

private extension View {
    func sessionHeaderHandle(_ session: RuntimeSession, draggable: Bool, select: @escaping () -> Void) -> some View {
        frame(maxHeight: .infinity)
            .contentShape(Rectangle())
            .onTapGesture(perform: select)
            .sessionDrag(session, when: draggable)
    }
}

private struct HeaderActivity: View {
    @Environment(\.theme) private var theme
    let session: RuntimeSession

    var body: some View {
        ViewThatFits(in: .horizontal) {
            line
            line.frame(minWidth: theme.scaled(28), idealWidth: theme.scaled(28), maxWidth: .infinity, alignment: .leading)
            Color.clear.frame(width: 0, height: 0)
        }
        .help(session.activity ?? "")
    }

    private var line: some View {
        SessionActivityText(session: session).appTextStyle(.footnote).foregroundStyle(theme.colors.inkMuted)
    }
}

/// Takes a new name for a session in place of the old one. Leaving the field gives it up.
struct SessionNameField: View {
    @Environment(SessionStore.self) private var sessions
    let session: RuntimeSession
    @Binding var renaming: Bool
    /// Runs after Return and Escape.
    var done: () -> Void = {}
    @State private var draft = ""
    @FocusState private var focused: Bool

    var body: some View {
        TextField("Name", text: $draft)
            .textFieldStyle(.plain)
            .focused($focused)
            .onAppear { draft = session.name }
            .task { focused = true }
            .onSubmit {
                sessions.rename(session, to: draft)
                renaming = false
                done()
            }
            .onExitCommand {
                renaming = false
                done()
            }
            .onChange(of: focused) { _, focused in
                if !focused { renaming = false }
            }
    }
}

private struct SessionName: View {
    @Environment(\.theme) private var theme
    let session: RuntimeSession
    @Binding var renaming: Bool
    let select: () -> Void
    let identifier: String
    @State private var hovered = false

    var body: some View {
        if renaming {
            SessionNameField(session: session, renaming: $renaming)
                .appTextStyle(.subhead).foregroundStyle(theme.colors.ink)
                .padding(.horizontal, 6).frame(minWidth: 120, maxWidth: 260).controlHeight(24)
                .background(theme.colors.well, in: RoundedRectangle(cornerRadius: Radius.xs, style: .continuous))
                .accessibilityIdentifier(identifier)
        } else if session.isOwner {
            Button {
                select()
                renaming = true
            } label: {
                GhostKeyFace(lit: hovered) { name }
            }
            .buttonStyle(.plain)
            .onHover { hovered = $0 }
            .animation(theme.motion.hover, value: hovered)
            .help(String(localized: "Rename"))
            .accessibilityHint(Text("Renames the session"))
            .accessibilityIdentifier(identifier)
        } else {
            name
        }
    }

    private var name: some View {
        Text(session.name).appTextStyle(.subhead).foregroundStyle(theme.colors.ink).lineLimit(1)
            .contentTransition(.interpolate)
    }
}

/// The session's menu: its work first (find, the branch's changes), then its place on the stage and who it is
/// shared with.
private struct SessionActions: View {
    @Environment(AppDependencies.self) private var deps
    @Environment(\.theme) private var theme
    @Environment(\.canvasPlace) private var canvasPlace
    let session: RuntimeSession
    let stageId: String
    let isFocused: Bool
    let projectEmbedded: Bool
    let canvasWide: Bool
    let widen: ((Bool) -> Void)?
    var find: (() -> Void)?
    @State private var open = false
    @State private var hovered = false

    var body: some View {
        Button { open.toggle() } label: {
            IconButtonFace(symbol: .more, size: 26, hovered: hovered, open: open)
        }
        .buttonStyle(PressScaleStyle(scale: 0.9))
        .onHover { hovered = $0 }
        .animation(theme.motion.hover, value: hovered)
        .animation(theme.motion.snappy, value: open)
        .help("Actions")
        .accessibilityLabel(Text("Actions"))
        .accessibilityIdentifier("\(stageId).actions")
        .kodosiPopover(isPresented: $open, arrowEdge: .bottom, alignment: .trailing) { menu.chromeScope() }
        .background {
            Color.clear.kodosiPopover(isPresented: Binding(get: { deps.workbench.overlay == .share(session.id) }, set: {
                if !$0 {
                    deps.workbench.close(.share(session.id))
                }
            })) {
                SessionSharingPopover(sessionId: session.id).chromeScope()
            }
        }
    }

    private var menu: some View {
        VStack(alignment: .leading, spacing: 2) {
            if let find {
                PanelMenuRow(Text("Find in chat"), icon: .search, identifier: "\(stageId).find", action: find)
            }
            if session.changes != nil {
                PanelMenuRow(Text(BranchChangesKey.title), icon: .diff, identifier: "\(stageId).showChanges") {
                    canvasPlace.showChanges(of: session, using: deps)
                }
            }
            if find != nil || session.changes != nil {
                PanelMenuDivider()
            }
            PanelMenuRow(Text("Minimize"), icon: .minimize, identifier: "\(stageId).minimize") {
                deps.stage.dismiss(session.id)
            }
            if !projectEmbedded {
                PanelMenuRow(Text(isFocused ? "Show all" : "Zoom"),
                             icon: isFocused ? .shrink : .expand,
                             identifier: "\(stageId).focus")
                {
                    deps.stage.toggleFocus(session.id)
                }
            }
            if let widen {
                PanelMenuRow(Text(canvasWide ? "Side by side" : "More room for the canvas"), icon: .canvas,
                             identifier: "\(stageId).canvasWide")
                {
                    widen(!canvasWide)
                }
            }
            if session.isOwner {
                PanelMenuRow(Text("Share…"), icon: .share, identifier: "\(stageId).share") {
                    deps.workbench.overlay = .share(session.id)
                }
            }
            PanelMenuRow(Text("Details"), icon: .info, identifier: "\(stageId).details") {
                deps.workbench.overlay = .details(session.id)
            }
            if session.isOwner, session.projectId != nil {
                PanelMenuRow(Text("Remove from project"), icon: .leave,
                             identifier: "\(stageId).removeFromProject", destructive: true)
                {
                    deps.commands.attempt {
                        try await deps.removeFromProject(session)
                    }
                }
            }
        }
        .padding(6).panelMenuWidth(220)
    }
}

struct DosiKeys: View {
    @Environment(AppDependencies.self) private var deps
    @Environment(\.theme) private var theme
    let sessionId: String
    let item: DosiItem
    let question: DosiQuestion
    @State private var hovered = false

    private var brief: Bool {
        !question.multiple && question.options.count <= 3 && question.options.allSatisfy { $0.count <= 12 }
    }

    var body: some View {
        ViewThatFits(in: .horizontal) {
            if brief {
                HStack(spacing: 4) {
                    face
                    ForEach(question.options, id: \.self) { option in
                        Button(option) { deps.dosi.answer(item, choices: [option]) }
                            .buttonStyle(.kodosi(.secondary, size: .small))
                            .accessibilityIdentifier("dosi.keys.\(AccessibilityIdentifier.token(option)).\(AccessibilityIdentifier.token(sessionId))")
                    }
                }
            }
            HStack(spacing: 4) {
                face
                Button("Answer") { deps.workbench.sidebar.openDosi() }.buttonStyle(.kodosi(.tinted, size: .small))
            }
            Button { deps.workbench.sidebar.openDosi() } label: {
                GhostKeyFace(lit: hovered) { DosiFace(mood: .asking, size: 16) }
            }
            .buttonStyle(PressScaleStyle(scale: 0.9))
            .onHover { hovered = $0 }
            .animation(theme.motion.hover, value: hovered)
            .help(question.question)
            .accessibilityLabel(Text("Answer"))
        }
        .accessibilityElement(children: .contain)
        .accessibilityLabel(Text(question.question))
    }

    private var face: some View {
        DosiFace(mood: .asking, size: 16).help(question.question)
    }
}
