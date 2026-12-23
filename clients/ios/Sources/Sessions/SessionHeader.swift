import KodosiBridge
import KodosiDesign
import SwiftUI

/// The bar over a session: its name, its chat or its terminal, who is here, its canvas and its actions.
struct SessionBar: ToolbarContent {
    @Bindable var controller: SessionController
    let session: RuntimeSession
    let system: ComputerPower.System?
    let viewers: [AvatarStack.Person]
    let canvas: CanvasStore

    var body: some ToolbarContent {
        ToolbarItem(placement: .principal) {
            SessionTitle(session: session, system: system, sign: session.sign,
                         rename: session.isOwner ? { controller.prompt = .rename(session) } : nil,
                         showChanges: controller.showChanges)
        }
        .sharedBackgroundVisibility(.hidden)
        ToolbarItemGroup(placement: .topBarTrailing) {
            if session.face != nil || controller.chatting {
                SessionFaceSwitch(face: $controller.face, identifier: "terminal.face")
            }
            if !viewers.isEmpty {
                AvatarStack(people: viewers, size: 22, limit: 3)
                    .accessibilityElement(children: .combine)
                    .accessibilityLabel(Text("Here now: \(viewers.map(\.name).joined(separator: ", "))"))
            }
            if session.canvas != nil {
                CanvasKey(session: session, canvas: canvas, identifier: "terminal.canvas") { controller.openCanvas() }
            }
            SessionMenu(controller: controller, session: session)
        }
        .sharedBackgroundVisibility(.hidden)
    }
}

struct SessionTitle: View {
    @Environment(\.theme) private var theme
    let session: RuntimeSession
    let system: ComputerPower.System?
    let sign: StatusSign.Form?
    let rename: (() -> Void)?
    let showChanges: () -> Void

    var body: some View {
        HStack(spacing: 10) {
            title
            if let changes = session.changes {
                BranchChangesKey(changes: changes, show: showChanges)
                    .accessibilityIdentifier("terminal.header.changes")
            }
        }
    }

    @ContentBuilder
    private var title: some View {
        if let rename {
            Button(action: rename) { label.frame(minHeight: 44).contentShape(Rectangle()) }
                .buttonStyle(PressScaleStyle(scale: 0.97))
                .accessibilityHint(Text("Renames the session"))
                .accessibilityIdentifier("terminal.header")
        } else {
            label
                .accessibilityElement(children: .combine)
                .accessibilityIdentifier("terminal.header")
        }
    }

    private var label: some View {
        HStack(spacing: 9) {
            AgentMark(session: session, size: 22, activity: session.mark(rested: .awake))
            VStack(alignment: .leading, spacing: 0) {
                HStack(spacing: 5) {
                    if rename != nil {
                        GhostKeyFace { name }
                    } else {
                        name
                    }
                    if session.workingHelpers > 0 {
                        HelperMarks(session: session).transition(AnyTransition.pop)
                    }
                    if let sign {
                        StatusSign(form: sign).transition(AnyTransition.pop)
                    }
                }
                ZStack(alignment: .leading) {
                    caption(of: captionKind)
                        .id(captionKind)
                        .transition(.opacity)
                }
                .appTextStyle(.caption)
                .lineLimit(1)
            }
        }
        .animation(theme.motion.soft, value: session.name)
        .animation(theme.motion.snappy, value: sign)
        .animation(theme.motion.snappy, value: session.workingHelpers > 0)
        .animation(theme.motion.fade, value: captionKind)
    }

    private var name: some View {
        Text(session.name)
            .appTextStyle(.subhead)
            .foregroundStyle(theme.colors.ink)
            .lineLimit(1)
            .contentTransition(.interpolate)
    }

    private enum Caption: Hashable {
        case away, notice(String), state(String), activity, place(String?)
    }

    private var captionKind: Caption {
        if session.isConnected, session.status == .offline {
            .away
        } else if session.isConnected, let notice = session.message {
            .notice(notice)
        } else if !session.isConnected {
            .state(session.statusLabel)
        } else if session.activity != nil || session.progress != nil {
            .activity
        } else {
            .place(session.place?.name ?? session.folderName)
        }
    }

    @ContentBuilder
    private func caption(of kind: Caption) -> some View {
        switch kind {
        case .away:
            Text(session.statusLabel)
                .foregroundStyle(theme.colors.caution)
        case let .notice(notice):
            Text(notice)
                .foregroundStyle(theme.colors.caution)
        case let .state(label):
            Text(label)
                .foregroundStyle(session.isTroubled ? theme.colors.caution : theme.colors.inkFaint)
        case .activity:
            SessionActivityText(session: session)
                .foregroundStyle(theme.colors.inkMuted)
        case .place:
            if let place = session.place {
                SessionLocation(
                    host: session.kind == .remote ? session.hostLabel : nil,
                    system: system,
                    glyph: PlaceGlyph.symbol(for: place.kind),
                    name: place.name,
                )
            } else {
                SessionLocation(host: session.hostLabel, system: system, glyph: .folder, name: session.folderName)
            }
        }
    }
}

struct SessionMenu: View {
    @Environment(\.theme) private var theme
    @Bindable var controller: SessionController
    let session: RuntimeSession
    /// It is a key among those of the terminal.
    var capped = false

    var actions: SessionActions {
        SessionActions(controller: controller, session: session, finds: !capped)
    }

    var body: some View {
        Menu { actions } label: {
            if capped {
                Image(icon: .menu)
                    .font(.system(size: 14, weight: .semibold))
                    .foregroundStyle(theme.colors.accentStrong)
                    .modifier(TerminalCapFace(highlighted: false, fills: true))
            } else {
                ActionsKey(lit: false).touchTarget()
            }
        }
        .menuStyle(.button)
        .buttonStyle(PressScaleStyle(scale: 0.9))
        .accessibilityLabel(Text("Session actions"))
        .accessibilityIdentifier("terminal.menu")
    }
}

struct SessionActions: View {
    @Environment(AppModel.self) private var model
    @Bindable var controller: SessionController
    let session: RuntimeSession
    let finds: Bool

    var body: some View {
        if finds, controller.showsChat, !session.showsChatProgress {
            Button("Find in chat", icon: .search) { controller.finding = true }
                .accessibilityIdentifier("terminal.menu.find")
        }
        if session.canControl {
            Section {
                Button("Open Browser", icon: .browserA) {
                    model.openBrowser(of: session)
                    controller.canvasOpen = true
                }
                .accessibilityIdentifier("terminal.menu.browser")
                if session.showsScreen == true {
                    Button("Open Screen", icon: CanvasSymbol.screen) {
                        model.openScreen(of: session)
                        controller.canvasOpen = true
                    }
                    .accessibilityIdentifier("terminal.menu.screen")
                }
                Button("Add a File…", icon: CanvasSymbol.addFile) { controller.addingFile = true }
                    .accessibilityIdentifier("terminal.menu.addFile")
            }
        }
        Section {
            if session.isOwner {
                Button("Rename", icon: .edit) { controller.prompt = .rename(session) }
                    .accessibilityIdentifier("terminal.menu.rename")
                Button("Share…", icon: .share) { controller.sharing = true }
                    .accessibilityIdentifier("terminal.menu.sharing")
            } else {
                Button("Sharing", icon: .shared) { controller.sharing = true }
                    .accessibilityIdentifier("terminal.menu.sharing")
            }
            if session.canControl {
                Button("Interrupt", icon: .stop.fill, action: controller.interrupt)
                    .accessibilityIdentifier("terminal.menu.interrupt")
            }
        }
        if session.canLeave || session.canClose { Divider() }
        SessionEndKeys(session: session, prompt: $controller.prompt)
    }
}

struct ActionsKey: View {
    @Environment(\.theme) private var theme
    let lit: Bool

    var body: some View {
        Image(icon: .menu)
            .font(.system(size: 11.5, weight: .semibold))
            .foregroundStyle(theme.colors.accentStrong)
            .frame(width: 26, height: 26)
            .background {
                if lit {
                    BezelBackground(
                        shape: RoundedRectangle(cornerRadius: Radius.xs, style: .continuous),
                        fill: theme.colors.accentSoft,
                        bezel: .quiet,
                    )
                }
            }
            .contentShape(Rectangle())
    }
}
