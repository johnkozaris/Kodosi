import AppKit
import KodosiBridge
import KodosiDesign
import SwiftUI

struct SidebarMenu: View {
    @Environment(PeopleStore.self) private var people
    @Environment(\.theme) private var theme
    @State private var open = false
    @State private var hovered = false
    @State private var signingOut = false
    /// A picture alone, the picture with the word Menu, or that with the rest of the row.
    enum Form {
        case icon, named, filling
    }

    let selected: Bool
    var form = Form.icon
    var size: CGFloat = 34
    var alignment: HorizontalAlignment = .trailing

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: Radius.md, style: .continuous)
        let lit = hovered || open || selected
        Button { open.toggle() } label: {
            face(lit: lit)
                .background { BezelBackground(shape: shape, fill: theme.buttonFace(lit: lit), bezel: .quiet) }
                .contentShape(shape)
        }
        .buttonStyle(PressScaleStyle(scale: form == .icon ? 0.95 : 0.97))
        .overlay(alignment: .topTrailing) {
            if form == .icon, !people.incoming.isEmpty {
                CountBadge(count: people.incoming.count).offset(x: 5, y: -5)
                    .allowsHitTesting(false)
                    .transition(AnyTransition.pop)
            }
        }
        .onHover { hovered = $0 }
        .animation(theme.motion.hover, value: lit)
        .animation(theme.motion.snappy, value: people.incoming.count)
        .sidebarMenuTip(shown: form == .icon)
        .accessibilityLabel(Text("Menu"))
        .accessibilityIdentifier("sidebar.menu")
        .kodosiPopover(isPresented: $open, arrowEdge: .top, alignment: alignment) {
            SidebarMenuList { signingOut = true }
        }
        .asksToSignOut($signingOut)
    }

    @ContentBuilder
    private func face(lit: Bool) -> some View {
        if form != .icon {
            HStack(spacing: 7) {
                Image(icon: .appMenu).font(scaled: 13, weight: .bold)
                    .foregroundStyle(theme.colors.ink)
                Text("Menu")
                    .appTextStyle(.subhead).fontWeight(.semibold).lineLimit(1)
                    .foregroundStyle(theme.colors.ink)
                if form == .filling {
                    Spacer(minLength: 0)
                }
                if !people.incoming.isEmpty {
                    CountBadge(count: people.incoming.count)
                        .transition(AnyTransition.pop)
                }
            }
            .padding(.horizontal, 14)
            .frame(maxWidth: form == .filling ? .infinity : nil).frame(height: size)
        } else {
            Image(icon: .appMenu).font(.system(size: size * 0.44, weight: .semibold))
                .foregroundStyle(lit ? theme.colors.ink : theme.colors.inkMuted)
                .frame(width: size, height: size)
        }
    }
}

private struct SidebarMenuList: View {
    @Environment(AppDependencies.self) private var deps
    @Environment(\.theme) private var theme
    @Environment(\.closePanel) private var close
    private enum Flyout { case usage, takeover }
    @State private var flyout: Flyout?

    private func showing(_ item: Flyout) -> Binding<Bool> {
        Binding { flyout == item } set: { flyout = $0 ? item : nil }
    }

    let signOut: () -> Void

    private var takeoverSession: RuntimeSession? {
        func eligible(_ session: RuntimeSession) -> Bool {
            session.kind == .local && session.hasPrivateDesktop && !deps.canvas.watchingWindow(session)
        }
        if let selected = deps.stage.selected.flatMap(deps.session), eligible(selected) { return selected }
        return deps.dosi.status.on ? deps.dosi.canvases.first(where: eligible) : nil
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 2) {
            Group {
                PanelMenuRow(Text("Machines"), icon: .machines, identifier: "sidebar.machines") { deps.workbench.showMachines() }
                    .onHover(perform: closeFlyout)
                if let session = takeoverSession {
                    TakeoverEntry(DesktopTools(session, store: deps.canvas), content: takeover)
                }
                if deps.notes.notebook != nil {
                    PanelMenuRow(Text("Notes"), icon: .notes, identifier: "sidebar.notes") { deps.openNotes() }
                        .onHover(perform: closeFlyout)
                }
            }
            if showsUsage {
                UsageMenuRow(launcher: deps.launcher, open: showing(.usage))
                    .kodosiFlyout(isPresented: flyout == .usage) {
                        UsagePanel(launcher: deps.launcher, start: start)
                    }
                    .transition(.opacity)
            }
            Group {
                PanelMenuRow(Text("Friends"), icon: .friends, identifier: "header.people") {
                    deps.workbench.section = .people
                } trailing: {
                    if !deps.people.incoming.isEmpty {
                        CountBadge(count: deps.people.incoming.count)
                    }
                }
                PanelMenuRow(Text("Resume a conversation"), icon: .history, identifier: "sidebar.resume") { deps.workbench.overlay = .history }
                PanelMenuDivider()
                PanelMenuRow(Text("Settings"), icon: .settings, identifier: "header.settings") { deps.workbench.section = .settings }
                PanelMenuRow(Text("About Kodosi"), icon: .about, identifier: "sidebar.about") { NSApp.orderFrontStandardAboutPanel(nil) }
                PanelMenuRow(Text(verbatim: deps.updater.actionTitle), icon: .download, identifier: "sidebar.updates") { deps.updater.restart() }
                    .disabled(!deps.updater.canAct)
                if deps.account.userId != nil {
                    PanelMenuDivider()
                    PanelMenuRow(Text("Sign out…"), icon: .leave, identifier: "sidebar.signOut", action: signOut)
                }
            }
            .onHover(perform: closeFlyout)
        }
        .padding(6)
        .panelMenuWidth(224)
        .task { await deps.launcher.look(usage: true) }
        .animation(theme.motion.fade, value: showsUsage)
    }

    private func takeover(_ choices: TakeoverChoices) -> some View {
        VStack(alignment: .leading, spacing: 2) {
            if choices.offersCopilot {
                FlyoutRow(title: choices.title, value: "", identifier: "desktop.takeover", open: showing(.takeover)) { lit in
                    Image(icon: .window).font(scaled: 12.5, weight: .semibold)
                        .foregroundStyle(lit ? theme.colors.ink : theme.colors.inkMuted)
                } trailing: {
                    EmptyView()
                }
                .kodosiFlyout(isPresented: flyout == .takeover) { choices }
            } else {
                // The menu stays until it runs, to say why it did not start.
                PanelMenuRow(choices.title, icon: .window, identifier: "desktop.takeover", action: choices.startApple)
                    .environment(\.closePanel, ClosePanelAction())
                    .onHover(perform: closeFlyout)
            }
            if let error = choices.failure {
                Text(verbatim: error).appTextStyle(.footnote).foregroundStyle(theme.colors.caution)
                    .fixedSize(horizontal: false, vertical: true).frame(width: 210).padding(8)
            }
        }
        .onChange(of: choices.active) { _, active in if active { close() } }
        .onDisappear(perform: choices.clearFailure)
    }

    private var showsUsage: Bool {
        deps.launcher.installed.contains(where: \.reportsUsage)
    }

    private func closeFlyout(_ inside: Bool) {
        if inside { flyout = nil }
    }

    private func start(_ info: AgentInfo, _ account: AgentAccount) {
        close()
        deps.newSession.choose(.here)
        var pick = deps.launcher.choice.pick(info.agent)
        pick.account = account.name
        deps.launcher.choose(.tab(info.agent))
        deps.launcher.choose(.pick(pick))
        deps.openLauncher()
    }
}

private extension View {
    @ContentBuilder
    func sidebarMenuTip(shown: Bool) -> some View {
        if shown {
            tip("Menu")
        } else {
            self
        }
    }
}
