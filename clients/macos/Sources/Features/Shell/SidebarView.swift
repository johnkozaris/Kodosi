import KodosiBridge
import KodosiDesign
import SwiftUI

enum SidebarSelection: Hashable {
    case project(String)
    case session(String)
    case people
    case settings
    case none
}

/// Where the pointer is over the sidebar. Dosi's eyes follow it.
@Observable
final class SidebarPointer {
    var location: CGPoint?
}

extension EnvironmentValues {
    @Entry var sidebarPointer: SidebarPointer?
}

struct SidebarView: View {
    let limit: CGFloat
    @Environment(AppDependencies.self) private var deps
    @Environment(\.theme) private var theme
    @Environment(\.onScreen) private var onScreen
    @Environment(\.scenePhase) private var scenePhase
    @Namespace private var pill
    @Namespace private var fold
    @State private var frames = FoldFrames()
    @State private var moving: Set<FoldMark> = []
    @State private var pointer = SidebarPointer()
    @State private var collapsedFolders: Set<String> = []
    @State private var collapsedComputers: Set<String> = []

    private var selection: SidebarSelection {
        let workbench = deps.workbench
        switch workbench.section {
        case .sessions: return workbench.stage.selected.map(SidebarSelection.session) ?? .none
        case .projects: return workbench.selectedProjectId.map(SidebarSelection.project) ?? .none
        case .people: return .people
        case .settings: return .settings
        }
    }

    private var shouldEndDictation: Bool {
        let phase = deps.dosiDictation.phase
        guard phase != .off else { return false }
        return !deps.workbench.sidebar.showsDosi || !onScreen || deps.windows.notesFront
            || scenePhase == .background || (scenePhase == .inactive && phase == .listening)
    }

    var body: some View {
        let workbench = deps.workbench
        ZStack(alignment: .topLeading) {
            if workbench.sidebar.collapsed {
                SidebarRail(selection: selection, pill: pill).frame(width: Metrics.sidebarRailWidth).leaving(theme)
            } else {
                VStack(spacing: 0) {
                    HStack(spacing: 2) {
                        Color.clear.frame(maxWidth: .infinity).titleBarGap()
                        IconButton(title: "Go to…", symbol: .search, identifier: "sidebar.palette") {
                            workbench.overlay = .palette
                        }
                        IconButton(title: "Hide sidebar", symbol: .sidebar, identifier: "sidebar.toggle") {
                            workbench.sidebar.collapsed.toggle()
                        }
                    }
                    .frame(height: Metrics.titleBarHeight).padding(.trailing, 8)
                    header
                    let dosiWidth = min(workbench.sidebar.dosiWidth, limit)
                    let expandedWidth = min(workbench.sidebar.width, limit)
                    if workbench.sidebar.dosiOpen {
                        DosiPanel().frame(width: dosiWidth).leaving(theme)
                    } else {
                        expanded.frame(width: expandedWidth).leaving(theme)
                    }
                }
                .frame(width: min(workbench.sidebar.dosiOpen ? workbench.sidebar.dosiWidth : workbench.sidebar.width, limit), alignment: .leading)
                .leaving(theme)
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        .clipped()
        .overlay(alignment: .topLeading) {
            if !theme.motion.reduced {
                FoldFlights(place: workbench.sidebar.foldPlace, moving: $moving)
            }
        }
        .coordinateSpace(.named(FoldFrames.space))
        .onContinuousHover(coordinateSpace: .named(FoldFrames.space)) { phase in
            switch phase {
            case let .active(location): pointer.location = location
            case .ended: pointer.location = nil
            }
        }
        .environment(\.sidebarFold, fold)
        .environment(\.sidebarFrames, frames)
        .environment(\.sidebarPointer, pointer)
        .environment(\.sidebarFolding, theme.motion.reduced ? [] : moving)
        .onChange(of: shouldEndDictation) { _, shouldEnd in
            if shouldEnd {
                deps.dosiDictation.end()
            }
        }
        .onDisappear { deps.dosiDictation.end() }
        .animation(theme.motion.soft, value: workbench.sidebar.dosiOpen)
        .animation(theme.motion.soft, value: workbench.sidebar.collapsed)
        .animation(theme.motion.select, value: selection)
        .animation(theme.motion.spring, value: deps.sessions.ids)
        .animation(theme.motion.spring, value: deps.projects.invitations.map(\.id))
        .animation(theme.motion.spring, value: deps.projects.entries.map(\.id))
        .animation(theme.motion.spring, value: workbench.stage.unreads)
    }

    private var header: some View {
        HStack(spacing: 8) {
            if deps.workbench.sidebar.dosiOpen {
                DosiBackButton().transition(Self.back(theme))
            }
            KodosiWordmark(size: 16)
            Spacer(minLength: 8)
            if deps.workbench.sidebar.dosiOpen, deps.dosiCanvas != nil {
                DosiCanvasKey().transition(Self.back(theme))
            }
            if deps.workbench.sidebar.dosiOpen, deps.dosi.hasItems {
                DosiNewChatButton().transition(Self.back(theme))
            }
        }
        .frame(height: 30)
        .padding(.leading, deps.workbench.sidebar.dosiOpen ? 10 : 14).padding(.trailing, 8).padding(.top, 4)
    }

    private static func back(_ theme: AppTheme) -> AnyTransition {
        guard !theme.motion.reduced else { return .identity }
        return .asymmetric(
            insertion: AnyTransition.pop.animation(theme.motion.snappy),
            removal: AnyTransition.pop.animation(theme.motion.fade),
        )
    }

    private var expanded: some View {
        VStack(spacing: 0) {
            HStack(spacing: 8) {
                NewSessionButton()
                StageLayoutSwitch()
            }
            .padding(.horizontal, 12).padding(.top, 10).padding(.bottom, 6)
            ScrollViewReader { reader in
                SteadyScrollView {
                    let listing = deps.sidebarListing
                    VStack(alignment: .leading, spacing: 16) {
                        projects
                        if !listing.unreads.isEmpty {
                            VStack(alignment: .leading, spacing: 2) {
                                SidebarSectionHeader(title: "Unreads", identifier: "sidebar.unreads")
                                ForEach(listing.unreads, id: \.self) { id in
                                    OneSession(id) { SidebarSessionRow(session: $0, selected: selection == .session(id), pill: pill) }
                                        .transition(AnyTransition.rise)
                                }
                            }
                        }
                        if listing.unreads.isEmpty || !listing.pinned.isEmpty || !listing.computers.isEmpty {
                            terminals(listing)
                        }
                    }
                    .padding(.horizontal, 8).padding(.vertical, 8)
                }
                .scrollIndicators(.never)
                .onChange(of: selection) { _, chosen in
                    if case let .session(id) = chosen { reader.scrollTo(id) }
                }
            }
            .onGeometryChange(for: CGRect.self) { $0.frame(in: .named(FoldFrames.space)) } action: { frames.views[.row] = $0 }
            if deps.dosi.status.on {
                SidebarDosiRow().padding(.horizontal, 8).padding(.top, 6)
            }
            footer
        }
    }

    private var projects: some View {
        let foldable = !deps.projects.entries.isEmpty || !deps.projects.invitations.isEmpty
        let collapsed = foldable && deps.workbench.sidebar.projectsCollapsed
        return VStack(alignment: .leading, spacing: 2) {
            SidebarSectionHeader(
                title: "Projects", identifier: "sidebar.projects", collapsed: foldable ? collapsed : nil,
                open: foldable ? {
                    withAnimation(theme.motion.spring) {
                        deps.workbench.sidebar.projectsCollapsed.toggle()
                    }
                } : nil,
            ) {
                if collapsed { ProjectFoldMarks() }
            } accessory: {
                IconButton(title: "New project", symbol: .add, identifier: "projects.create", size: 22) {
                    if deps.account.isReady {
                        deps.workbench.overlay = .newProject
                    } else {
                        deps.beginSignIn()
                    }
                }
                .disabled(deps.account.signingIn)
            }
            .background(alignment: .leading) {
                if collapsed {
                    projectFoldMarks(deps.projects.entries)
                }
            }
            if !collapsed {
                ForEach(deps.projects.invitations) { invitation in
                    SidebarInvitationRow(invitation: invitation).transition(AnyTransition.rise)
                }
                ForEach(deps.projects.entries) { project in
                    SidebarProjectRow(project: project, selected: selection == .project(project.id), pill: pill)
                        .transition(AnyTransition.rise)
                }
            }
        }
    }

    private func terminals(_ listing: SidebarListing) -> some View {
        let pinned = listing.pinned
        let computers = listing.computers
        let titled = computers.contains { $0.deviceId != nil }
        return VStack(alignment: .leading, spacing: 2) {
            if !titled {
                SidebarSectionHeader(title: "Sessions", identifier: "sidebar.terminals") {
                    deps.workbench.section = .sessions
                }
            }
            if !pinned.isEmpty {
                SidebarPinnedHeader()
                ArrangedRows(sessions: pinned, arrange: deps.stage.arrangePins) { session in
                    SidebarSessionRow(session: session, selected: selection == .session(session.id), pill: pill)
                }
                .transition(AnyTransition.rise)
            }
            ForEach(computers) { computer in
                let collapsed = titled && collapsedComputers.contains(computer.id)
                if titled {
                    SidebarComputerHeader(computer: computer, collapsed: collapsed, first: computer.id == computers.first?.id && pinned.isEmpty) {
                        withAnimation(theme.motion.spring) {
                            collapsedComputers.formSymmetricDifference([computer.id])
                        }
                    }
                    .background(alignment: .leading) {
                        if collapsed {
                            foldMarks(computer.sessionIds)
                        }
                    }
                }
                if !collapsed {
                    ArrangedFolders(computer: computer, collapsed: collapsedFolders, sessions: deps.sessions) { folder, isFirst in
                        folderHeader(folder, on: computer, underCaption: titled && isFirst)
                    } row: { session in
                        SidebarSessionRow(session: session, selected: selection == .session(session.id), pill: pill, showsOwner: false)
                    }
                }
            }
        }
    }

    @ContentBuilder
    private func folderHeader(_ folder: SessionFolder, on computer: SessionComputer, underCaption: Bool) -> some View {
        if let directory = folder.directory {
            let collapsed = collapsedFolders.contains(folder.id)
            SidebarFolderHeader(computer: computer, folder: folder, directory: directory, collapsed: collapsed, underCaption: underCaption) {
                withAnimation(theme.motion.spring) {
                    collapsedFolders.formSymmetricDifference([folder.id])
                }
            }
            .folderDrag(folder, computerId: computer.id, when: computer.folders.count { $0.directory != nil } > 1)
            .background(alignment: .leading) {
                if collapsed {
                    foldMarks(folder.sessionIds)
                }
            }
        }
    }

    private func projectFoldMarks(_ projects: [ProjectEntry]) -> some View {
        ZStack {
            ForEach(projects) { project in
                Color.clear.frame(width: 22, height: 22).fold(.project(project.id), at: .row, tucked: true)
            }
        }
        .frame(width: 13)
        .padding(.leading, SidebarIndent.header)
    }

    private func foldMarks(_ sessions: [String]) -> some View {
        ZStack {
            ForEach(sessions, id: \.self) { id in
                Color.clear.frame(width: 22, height: 22).fold(.session(id), at: .row)
            }
        }
        .frame(width: 13)
        .padding(.leading, SidebarIndent.header)
    }

    private var footer: some View {
        let signedIn = deps.signInPrompt == nil
        // Signed out with nothing under way, Sign in is short and Menu keeps its word beside it.
        let account = deps.account
        let menu: SidebarMenu.Form = signedIn ? .filling
            : account.state.step == .signedOut ? .named : .icon
        return VStack(spacing: 2) {
            NotificationOffer()
            if deps.updater.waiting {
                Button { deps.updater.restart() } label: {
                    HStack(spacing: 10) {
                        Image(icon: .download).font(scaled: 13, weight: .medium)
                            .foregroundStyle(deps.updater.critical ? theme.colors.caution : theme.colors.accentStrong)
                            .frame(width: 22)
                        Text("Restart to Update").appTextStyle(.body).foregroundStyle(theme.colors.ink)
                        Spacer(minLength: 0)
                    }
                    .padding(.horizontal, 8).frame(height: 32)
                    .hoverRow(selected: false)
                }
                .buttonStyle(.plain)
                .accessibilityIdentifier("sidebar.update")
                .disabled(!deps.updater.canAct)
                .padding(.horizontal, 8)
            }
            HStack(spacing: signedIn ? 4 : 8) {
                AccountCapsule()
                SidebarMenu(selected: selection == .people || selection == .settings, form: menu)
            }
            .padding(.leading, signedIn ? 7 : 12).padding(.trailing, 12)
            .padding(.top, 6)
        }
        .padding(.top, 2).padding(.bottom, Metrics.frameInset)
    }
}
