import KodosiBridge
import KodosiDesign
import SwiftUI

/// Where the person starts a session: on the start page, and over the window for a new one beside others.
struct AgentLauncher: View {
    enum Menu {
        case computer, folder, project, account, model, modes
    }

    @Environment(AppDependencies.self) private var deps
    @Environment(\.theme) private var theme
    var centered = false
    var focus = 0
    var close: (() -> Void)?
    @State private var showsAll = false
    @State private var menu: Menu?
    @State private var pickingFolder: Task<Void, Never>?
    @State private var focusRequest = 1

    private static let bandHeight: CGFloat = 42
    private static let width: CGFloat = 680

    private var new: NewSession {
        deps.newSession
    }

    private var active: Bool {
        close != nil || (deps.workbench.section == .sessions && deps.workbench.keyboard.stageTakesKeys)
    }

    private var computer: String? {
        new.place?.computer
    }

    private var available: Bool {
        new.available
    }

    private var hasOtherComputers: Bool {
        computer != nil || !deps.account.computers.isEmpty || !deps.power.asleep(among: deps.account.devices).isEmpty
    }

    private var computerName: String {
        guard let computer else { return String(localized: "This Mac") }
        guard let device = deps.account.devices.first(where: { $0.deviceId == computer }) else { return String(localized: "Offline") }
        let name = deps.deviceLabels.device(device)
        return available ? name : String(localized: "\(name) is offline")
    }

    private var launcher: LauncherState {
        new.launcher
    }

    private var terminalTheme: AppTheme {
        let base = AppTheme(look: deps.terminalLook)
        return AppTheme(colors: base.colors, motion: theme.motion, isDark: base.isDark, textScale: theme.textScale, appFont: theme.appFont)
    }

    private var ink: AppTheme.Colors {
        terminalTheme.colors
    }

    private var choice: AgentChoice {
        launcher.choice
    }

    private var plan: LaunchPlan {
        new.plan
    }

    private var info: AgentInfo? {
        new.agent
    }

    /// What an open menu is about: the agent of a computer that can be reached.
    private var subject: String? {
        available ? "\(computer ?? "")|\(choice.agent ?? "")|\(info?.installed == true)" : nil
    }

    private var showsProjectControl: Bool {
        !deps.projects.entries.isEmpty || new.project != nil
    }

    private var projectName: String? {
        new.project.flatMap { deps.projects.project($0)?.name }
    }

    private var sharedMembers: [ProjectMemberEntry] {
        guard let project = new.project, let members = deps.projects.details[project]?.members else { return [] }
        let eligible = deps.people.eligibleFriendIds
        return members.filter { eligible.contains($0.userId) }
    }

    private var sharedPeople: [AvatarStack.Person] {
        sharedMembers.map { AvatarStack.Person(id: $0.userId, name: $0.personName) }
    }

    private var tabItems: [AgentTabs.Item] {
        let agents = launcher.catalog?.agents ?? []
        let shown = agents.filter { $0.installed || showsAll || $0.agent == choice.agent }
        return shown.map { AgentTabs.Item(id: $0.agent, kind: $0.kind, installed: $0.installed) }
            + [AgentTabs.Item(id: "shell", kind: .shell, installed: true)]
    }

    var body: some View {
        VStack(alignment: .center, spacing: 12) {
            card
            if computer == nil {
                resumeKey
                    .transition(.opacity)
            }
            if let failure = new.failure {
                ErrorNote(message: failure).frame(maxWidth: Self.width).transition(.opacity)
            }
        }
        .animation(theme.motion.snappy, value: new.project)
        .animation(theme.motion.fade, value: computer == nil)
        .animation(theme.motion.fade, value: new.failure)
        .task(id: available ? computer ?? "" : nil) {
            guard available else { return }
            let launcher = launcher
            await launcher.refresh()
            guard !Task.isCancelled else { return }
            _ = try? await launcher.folders()
        }
        .onChange(of: subject) { closeMenu() }
        .onChange(of: focus, initial: true) { new.settle() }
        .onDisappear {
            new.leave()
            pickingFolder?.cancel()
        }
        .task(id: new.project) {
            if let project = new.project, deps.projects.details[project] == nil {
                try? await deps.projects.loadDetail(project)
            }
        }
        .task(id: available ? launcher.usageSourceID : nil) {
            if available { await launcher.refreshUsage() }
        }
        .task(id: subject) {
            if available, let agent = choice.agent {
                await launcher.loadModels(agent)
            }
        }
    }

    private var card: some View {
        let shape = RoundedRectangle(cornerRadius: Radius.lg, style: .continuous)
        let floating = close != nil
        return terminal
            .frame(idealWidth: Self.width, maxWidth: Self.width)
            .clipShape(shape)
            .background {
                shape.fill(ink.terminal)
                    .shadow(
                        color: theme.colors.shadow.opacity(floating ? (theme.isDark ? 0.64 : 0.28) : (theme.isDark ? 0.52 : 0.16)),
                        radius: floating ? 26 : 14,
                        x: floating ? 0 : 3,
                        y: floating ? 12 : 8,
                    )
            }
            .overlay {
                shape.strokeBorder(theme.colors.hairline.opacity(theme.isDark ? 0.72 : 0.9), lineWidth: 0.5)
                    .allowsHitTesting(false)
            }
            .accessibilityElement(children: .contain)
            .accessibilityIdentifier("launcher.preview")
    }

    private var terminal: some View {
        VStack(alignment: .leading, spacing: 0) {
            band
            VStack(alignment: .leading, spacing: 10) {
                commandLine
                promptBody
                footer.disabled(!available)
            }
            .padding(.horizontal, 16)
            .padding(.top, 14)
            .padding(.bottom, 12)
            .frame(maxWidth: .infinity, alignment: .topLeading)
            .background(ink.terminal)
            .contentShape(Rectangle())
            .onTapGesture { focusRequest += 1 }
            LauncherNotes(
                project: projectName, members: sharedMembers, separate: plan.offersBothViews,
                reconnect: !available || (!deps.account.online && deps.account.hasOtherDevices) ? { deps.account.retryConnection() } : nil,
            )
        }
        .terminalScope(deps.terminalLook)
    }

    private var band: some View {
        HStack(alignment: .bottom, spacing: 8) {
            AgentTabs(
                items: tabItems, selection: choice.agent ?? "shell",
                hidden: (launcher.catalog?.agents ?? []).count { !$0.installed && $0.agent != choice.agent },
                showsAll: $showsAll,
            ) { id in
                choose { new.choose(.tab(id == "shell" ? nil : id)) }
            }
            .disabled(!available)
            .layoutPriority(1)
            Spacer(minLength: 6)
            if showsProjectControl {
                projectKey
                    .padding(.bottom, 5)
            }
            if let close {
                IconButton(title: "Close", symbol: .close, identifier: "launcher.close", size: 26, action: close)
                    .padding(.bottom, 5)
            }
        }
        .padding(.horizontal, 10)
        .frame(maxWidth: .infinity, minHeight: Self.bandHeight, maxHeight: Self.bandHeight, alignment: .bottomLeading)
        .background(ink.band)
    }

    private var commandLine: some View {
        HStack(spacing: 5) {
            if hasOtherComputers {
                computerKey
                Text(verbatim: "/")
                    .appTextStyle(.footnote)
                    .foregroundStyle(ink.inkFaint.opacity(0.6))
                    .accessibilityHidden(true)
            }
            folderKey.disabled(!available)
            if let info, info.installed {
                Text(verbatim: "❯")
                    .font(Font(ComposerTextField.commandFont(terminalTheme) as CTFont))
                    .foregroundStyle(ink.accent)
                    .padding(.leading, 4)
                    .fixedSize()
                    .layoutPriority(1)
                    .accessibilityHidden(true)
                Text(verbatim: info.program)
                    .font(Font(ComposerTextField.commandFont(terminalTheme) as CTFont))
                    .foregroundStyle(info.kind.commandInk(in: terminalTheme))
                    .fixedSize()
                    .layoutPriority(1)
                if !info.addsAccounts, info.accounts.count == 1, let limit = plan.usage(of: plan.account) {
                    UsageDial(limit: limit, size: 24)
                        .tip(verbatim: limit.spokenWithReset)
                        .accessibilityIdentifier("launcher.usage")
                }
            }
            Spacer(minLength: 0)
        }
    }

    private var promptBody: some View {
        @Bindable var new = new
        return Group {
            if let info, !info.installed {
                HStack(spacing: 6) {
                    Text(verbatim: "❯")
                        .foregroundStyle(ink.accent)
                    Text(verbatim: info.install)
                        .foregroundStyle(ink.inkMuted)
                        .lineLimit(2)
                    CursorBlock(width: 9, height: 18, blink: .typing).id(info.install)
                }
                .font(Font(ComposerTextField.commandFont(terminalTheme) as CTFont))
            } else if let info {
                ComposerTextField(
                    text: $new.prompt,
                    placeholder: String(localized: "Ask \(info.kind.label)…"),
                    style: .prompt,
                    maxLines: 9,
                    identifier: "launcher.prompt",
                    accessibilityLabel: String(localized: "First prompt"),
                    focusRequest: .init(focus + focusRequest),
                    onSubmit: start,
                )
            } else {
                HStack(alignment: .top, spacing: 7) {
                    Text(verbatim: "❯")
                        .font(Font(ComposerTextField.commandFont(terminalTheme) as CTFont))
                        .foregroundStyle(ink.accent)
                        .controlHeight(ComposerTextField.launcherRowHeight)
                        .accessibilityHidden(true)
                    ComposerTextField(
                        text: $new.command,
                        placeholder: String(localized: "Type a command"),
                        style: .command,
                        maxLines: 5,
                        identifier: "launcher.prompt",
                        accessibilityLabel: String(localized: "Command"),
                        focusRequest: .init(focus + focusRequest),
                        onSubmit: start,
                    )
                }
            }
        }
        .frame(maxWidth: .infinity, minHeight: centered ? 68 : 54, alignment: .topLeading)
        .padding(.leading, 2)
    }

    private var footer: some View {
        let options = HStack(spacing: 2) {
            if let info, info.installed {
                if info.accounts.count > 1 || info.addsAccounts {
                    accountKey(info).transition(AnyTransition.pop)
                }
                if plan.listsModels || !plan.efforts.isEmpty || info.fast {
                    modelKey(info)
                        .layoutPriority(1)
                        .transition(AnyTransition.pop)
                }
                if info.permissions.count > 1 || !plan.outputs.isEmpty {
                    modesKey(info).transition(AnyTransition.pop)
                }
            }
        }
        .padding(.leading, -10)
        let controls = HStack(spacing: 8) {
            if let info, info.installed, info.chat {
                SessionFaceSwitch(face: Binding { SessionFace(chat: plan.chat) } set: { face in
                    if face != SessionFace(chat: plan.chat) { change { $0.chat = face == .chat } }
                }, identifier: "launcher.view")
                    .transition(AnyTransition.pop)
            }
            Button(action: start) {
                HStack(spacing: 7) {
                    Text(startTitle).fixedSize(horizontal: true, vertical: false)
                    Image(icon: .return).font(scaled: 11, weight: .bold).opacity(0.6)
                }
                .shimmer(new.starting)
            }
            .buttonStyle(.kodosi(.primary))
            .keyboardShortcut(.defaultAction)
            .disabled(!new.ready)
            .accessibilityIdentifier("launcher.start")
        }
        return ViewThatFits(in: .horizontal) {
            HStack(spacing: 8) {
                options
                Spacer(minLength: 4)
                controls
            }
            VStack(alignment: .leading, spacing: 8) {
                options
                controls.frame(maxWidth: .infinity, alignment: .trailing)
            }
        }
    }

    private var resumeKey: some View {
        Button {
            deps.workbench.overlay = .history
        } label: {
            HStack(spacing: 6) {
                Image(icon: .history).font(scaled: 12, weight: .semibold)
                Text("Resume a conversation")
            }
        }
        .buttonStyle(.kodosi(close != nil ? .secondary : .ghost, size: .small))
        .accessibilityIdentifier("launcher.resume")
    }

    private var projectKey: some View {
        let crowded = tabItems.count > 5
        let compact = tabItems.count > 4
        return Group {
            if let id = new.project {
                LauncherKey(
                    title: deps.projects.selectionLabel(id), boxed: true, maxWidth: crowded ? 68 : compact ? 92 : 132,
                    open: menu == .project, identifier: "launcher.project", label: String(localized: "Project"),
                ) {
                    ProjectSigil(key: id, size: 15)
                } accessory: {
                    if !sharedPeople.isEmpty {
                        AvatarStack(people: sharedPeople, size: 15, limit: crowded ? 1 : compact ? 2 : 3, ring: ink.band)
                    }
                } action: {
                    toggle(.project)
                }
            } else {
                IconButton(
                    title: "Put in a project", symbol: .projects, identifier: "launcher.project", size: 26,
                    open: menu == .project,
                ) {
                    toggle(.project)
                }
            }
        }
        .disabled(new.starting)
        .kodosiPopover(isPresented: presented(.project), alignment: .trailing) {
            PickerList(rows: PickerRow.projects(deps, current: new.project) { new.project = $0; closeMenu() },
                       identifier: "launcher.list.project", width: 268, close: closeMenu)
        }
    }

    private var computerKey: some View {
        let system: ComputerPower.System? = computer == nil ? .mac : deps.power.system(of: computer)
        return LauncherKey(
            title: computerName, boxed: true, maxWidth: 150, open: menu == .computer,
            identifier: "launcher.computer", label: String(localized: "Computer"),
        ) {
            Image(icon: .computer(system)).font(scaled: 11, weight: .semibold).foregroundStyle(ink.inkMuted)
        } accessory: {} action: {
            toggle(.computer)
        }
        .kodosiPopover(isPresented: presented(.computer), alignment: .leading) {
            PickerList(rows: PickerRow.computers(deps, current: new.place) { new.choose($0); closeMenu() },
                       identifier: "launcher.list.computer", width: 250, close: closeMenu)
                .truncationMode(.middle)
        }
    }

    private var folderKey: some View {
        let folder = new.folder
        let path = folder.map { computer == nil ? tilde($0) : launcher.places?.shown($0) ?? $0 }
        return LauncherKey(
            title: path ?? "~", boxed: true, monospaced: true, maxWidth: 230, open: menu == .folder,
            identifier: "launcher.folder", label: String(localized: "Folder"), help: path,
        ) {
            Image(icon: .folder.fill).font(scaled: 11, weight: .semibold).foregroundStyle(TileTint.teal)
        } accessory: {} action: {
            toggle(.folder)
        }
        .kodosiPopover(isPresented: presented(.folder), alignment: .leading) {
            let launcher = launcher
            if let computer {
                RemoteFolders(launcher: launcher, computer: computerName, system: deps.power.system(of: computer), current: folder) { path in
                    pick(path, on: launcher)
                }
            } else {
                RecentFolders(
                    rows: PickerRow.folders(recents, places: launcher.places, current: folder) { pick($0, on: launcher) }, browse: browse,
                )
                .task { _ = try? await launcher.folders() }
            }
        }
    }

    /// The folders of this Mac that a person can want again, the home folder last.
    private var recents: [String] {
        let home = deps.storageBootstrap.defaultWorkingDirectory?.path
        var seen = Set([home].compactMap(\.self))
        let recent = launcher.places?.recent ?? deps.sessions.entries.filter { $0.kind == .local }.compactMap(\.localDirectory)
        let candidates = [new.chosenFolder, deps.settings.lastWorkingDir].compactMap(\.self) + recent
        return candidates.filter { seen.insert($0).inserted } + [home].compactMap(\.self)
    }

    private func pick(_ folder: String, on launcher: LauncherState) {
        new.choose(folder: folder, on: launcher)
        closeMenu()
    }

    private func browse() {
        closeMenu()
        pickingFolder?.cancel()
        pickingFolder = Task { [new, launcher, folder = new.folder] in
            if let folder = await pickWorkingDirectory(initialDirectory: folder), !Task.isCancelled {
                new.choose(folder: folder, on: launcher)
            }
        }
    }

    private func presented(_ kind: Menu) -> Binding<Bool> {
        Binding {
            menu == kind
        } set: { shown in
            if !shown, menu == kind {
                closeMenu()
            }
        }
    }

    private func toggle(_ kind: Menu) {
        guard menu != kind else { return closeMenu() }
        if kind == .account {
            Task { await launcher.refreshUsage() }
        } else if kind == .project {
            Task { await deps.projects.prefetchDetails() }
        }
        withAnimation(theme.motion.snappy) { menu = kind }
    }

    private func closeMenu() {
        guard menu != nil else { return }
        withAnimation(theme.motion.snappy) { menu = nil }
        focusRequest += 1
    }

    private var startTitle: LocalizedStringKey {
        guard let info else { return "Open" }
        return info.installed ? "Start" : "Install"
    }

    /// Every choice leads back to the words.
    private func choose(_ choice: () -> Void) {
        choice()
        deps.workbench.keyboard.stopWriting()
        if menu == nil { focusRequest += 1 } else { closeMenu() }
    }

    private func change(_ change: (inout AgentPick) -> Void) {
        choose { new.choose(change) }
    }

    private func start() {
        guard new.ready, active else { return }
        let project = new.project
        Task {
            guard let id = await new.start(), active else { return }
            close?()
            deps.activateSession(id, inProject: project)
        }
    }
}

private extension AgentLauncher {
    func accountKey(_ info: AgentInfo) -> some View {
        let account = plan.account
        let fallback = account?.title(program: info.program) ?? String(localized: "Account")
        let singleDefault = info.accounts.count <= 1 && (account == nil || account?.name == info.program || account?.name == "default")
        let title = singleDefault ? String(localized: "Account") : fallback
        let initial = String((account?.identity ?? title).prefix(1))
        let usage = plan.usage(of: account)
        let loading = plan.loadsUsage(of: account)
        let help = [account?.identity, usage?.spoken].compactMap(\.self).joined(separator: "\n")
        return LauncherKey(
            title: title, open: menu == .account, identifier: "launcher.account",
            label: String(localized: "Account"), help: help.isEmpty ? nil : help,
        ) {
            AccountMark(
                initial: initial, key: account?.signIn ?? "", signedIn: account?.identity != nil,
                size: usage == nil && !loading ? 16 : 19, usage: usage, loading: loading,
                tint: info.kind.tint(account: info.accounts.firstIndex { $0.name == account?.name }),
            )
        } accessory: {} action: {
            toggle(.account)
        }
        .kodosiPopover(isPresented: presented(.account), alignment: .leading) {
            AccountMenu(info: info, plan: plan, launcher: launcher, close: closeMenu) { name in
                // Whatever else the person chose while an account was added closed the menu.
                if menu == .account { change { $0.account = name } }
            }
        }
    }

    func modesKey(_ info: AgentInfo) -> some View {
        let permissions = plan.permissions
        let output = info.outputs.isEmpty ? info.defaultOutput : plan.output
        let caution = permissions == .unrestricted
        let title = if !plan.outputs.isEmpty, output != info.defaultOutput {
            "\(permissions.label) · \(output.label)"
        } else {
            permissions.label
        }
        return LauncherKey(
            title: title, caution: caution, open: menu == .modes,
            identifier: "launcher.modes", label: String(localized: "Permissions"),
            help: permissions.detail(for: info.kind),
        ) {
            if caution {
                Image(icon: permissions.symbol).font(scaled: 11, weight: .semibold).foregroundStyle(ink.caution)
            }
        } accessory: {} action: {
            toggle(.modes)
        }
        .kodosiPopover(isPresented: presented(.modes), alignment: .leading) {
            VStack(spacing: 0) {
                if info.permissions.count > 1 {
                    ChoiceBar(permissions, of: info.permissions, for: info.kind, identifier: "launcher.permissions") { picked in
                        new.choose { $0.permissions = picked }
                    }
                }
                if !plan.outputs.isEmpty {
                    if info.permissions.count > 1 {
                        Rectangle().fill(theme.colors.hairline.opacity(0.6)).frame(height: 0.5)
                    }
                    ChoiceBar(output, of: plan.outputs, identifier: "launcher.output") { picked in new.choose { $0.output = picked } }
                }
            }
            .frame(width: 300)
        }
    }

    func modelKey(_ info: AgentInfo) -> some View {
        let named = plan.model?.label ?? plan.pick?.model
        let title = named ?? String(localized: "Model")
        let level = plan.efforts.firstIndex { $0.id == plan.pick?.effort }
        let context = plan.context
        return LauncherKey(
            title: title,
            value: [title, level.map { plan.efforts[$0].label }, context?.label].compactMap(\.self).joined(separator: ", "),
            loading: plan.models == nil && launcher.loadingModels.contains(info.agent),
            open: menu == .model, identifier: "launcher.model", label: String(localized: "Model and effort"),
        ) {} accessory: {
            if let level {
                EffortBars(level: level, count: plan.efforts.count, height: 10)
                    .transition(AnyTransition.pop)
            }
            if let context {
                Text(verbatim: context.label).foregroundStyle(ink.inkMuted)
                    .transition(AnyTransition.pop)
            }
            if plan.fast {
                Image(icon: .bolt.fill).font(scaled: 9, weight: .bold).foregroundStyle(ink.accent)
                    .transition(AnyTransition.pop)
            }
        } action: {
            toggle(.model)
        }
        .kodosiPopover(isPresented: presented(.model), alignment: .leading) {
            ModelPicker(plan, loading: launcher.loadingModels.contains(info.agent), fast: info.fast, identifier: "launcher", close: closeMenu, pick: change)
                .task { await launcher.loadModels(info.agent, ask: true) }
        }
    }
}
