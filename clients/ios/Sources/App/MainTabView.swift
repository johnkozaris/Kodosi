import KodosiBridge
import KodosiDesign
import SwiftUI
import UIKit

enum MainTab: Hashable {
    case sessions, projects, dosi, machines, settings

    var title: String {
        switch self {
        case .sessions: String(localized: "Sessions")
        case .projects: String(localized: "Projects")
        case .dosi: String(localized: "Dosi")
        case .machines: String(localized: "Machines")
        case .settings: String(localized: "Settings")
        }
    }

    var symbol: KodosiIcon {
        switch self {
        case .sessions: .sessions
        case .projects: .projects
        case .dosi: .dosi
        case .machines: .machines
        case .settings: .settings
        }
    }

    var barKey: KodosiIcon {
        switch self {
        case .sessions: .placeSessions
        case .projects: .placeProjects
        case .dosi: .placeDosi
        case .machines: .placeMachines
        case .settings: .placeSettings
        }
    }
}

private enum BarKey: Hashable {
    case place(MainTab)
    case notes
    case more
}

struct MainTabView: View {
    @Environment(AppModel.self) private var model
    @Environment(\.theme) private var theme
    @Environment(\.wideLayout) private var wide
    @AppStorage(BarLayout.storageKey) private var layout = BarLayout()
    @State private var key = BarKey.place(.sessions)
    @State private var paths: [BarKey: NavigationPath] = [:]
    @State private var screens = PresentedScreens()

    private var narrow: Bool {
        !wide
    }

    private var keys: [BarKey] {
        guard narrow else {
            return [.place(.sessions), .place(.projects), .place(.dosi), .notes, .place(.machines), .place(.settings)]
        }
        return [.place(.sessions)] + layout.keyed.map { $0.place.map(BarKey.place) ?? .notes } + [last]
    }

    private var last: BarKey {
        layout.endsWithSettings ? .place(.settings) : .more
    }

    private var pendingAlert: PushNotifications.Opening? {
        model.inFront && model.account.isReady ? model.push.opened : nil
    }

    private var alertTarget: String? {
        pendingAlert.flatMap { model.sessions.entries.notificationTarget($0.session)?.id }
    }

    private func openAlert(_ target: String?) {
        model.push.opened = nil
        screens.close()
        show(.sessions, pages: target.map { [SessionRoute(sessionId: $0)] } ?? [])
    }

    var body: some View {
        TabView(selection: chosen) {
            ForEach(keys, id: \.self) { key in
                tab(key)
            }
        }
        .tabViewStyle(.sidebarAdaptable)
        .tint(theme.colors.accentStrong)
        .background(screens)
        .onChange(of: model.notes.raised) { _, raised in
            if raised {
                model.push.opened = nil
            } else if key == .notes {
                show(.sessions)
            }
        }
        .onChange(of: narrow) { _, _ in settle() }
        .onChange(of: layout) { _, _ in settle() }
        .onChange(of: model.sessions.entries, initial: true) { _, sessions in model.push.remember(sessions) }
        .onChange(of: alertTarget, initial: true) { _, target in
            if let target, target == alertTarget { openAlert(target) }
        }
        .onChange(of: pendingAlert != nil && model.sessions.complete, initial: true) { _, known in
            // A session that is not in a complete list has ended.
            if known, pendingAlert != nil { openAlert(alertTarget) }
        }
        .task(id: pendingAlert) {
            // Without a connection nobody knows whether the session still runs.
            guard let opened = pendingAlert, alertTarget == nil else { return }
            try? await Task.sleep(for: .seconds(10))
            guard !Task.isCancelled, pendingAlert == opened else { return }
            openAlert(alertTarget)
        }
        .onChange(of: model.openedInvite != nil, initial: true) { _, opened in
            guard opened else { return }
            show(.settings, pages: [PeopleRoute()])
        }
        .onChange(of: model.talkWanted, initial: true) { _, wanted in
            guard wanted else { return }
            screens.close()
            show(.dosi)
            if keyed(.dosi) { paths[.place(.dosi)] = nil }
        }
        .onChange(of: model.inFront ? model.shareRoute : nil, initial: true) { _, route in
            guard let route else { return }
            model.shareRoute = nil
            if !model.reviewingShares { screens.close() }
            switch route {
            case .dosi:
                show(.dosi)
                if keyed(.dosi) { paths[.place(.dosi)] = nil }
            case let .session(id):
                show(.sessions, pages: [SessionRoute(sessionId: id)])
            }
        }
    }

    private var chosen: Binding<BarKey> {
        Binding(
            get: { key },
            set: { next in
                model.push.opened = nil
                if next != key {
                    UIApplication.shared.sendAction(#selector(UIResponder.resignFirstResponder), to: nil, from: nil, for: nil)
                }
                if narrow, next == key, next == last {
                    paths[last] = nil
                }
                key = next
            },
        )
    }

    @TabContentBuilder<BarKey>
    private func tab(_ key: BarKey) -> some TabContent<BarKey> {
        let selected = key == self.key
        switch key {
        case let .place(place):
            Tab(value: key) {
                stack(key) { home(place) }
            } label: {
                mark(place.title, narrow ? place.barKey : selected ? place.symbol.fill : place.symbol)
            }
            .badge(model.calls(place) + (narrow && key == last ? restCalls : 0))
            .accessibilityLabel(Text(verbatim: place.title))
            .accessibilityIdentifier("tab.\(place)")
        case .notes:
            Tab(value: key) {
                NotesPlace()
            } label: {
                mark(BarPlace.notes.title, narrow ? BarPlace.notes.barKey : selected ? BarPlace.notes.symbol.fill : BarPlace.notes.symbol)
            }
            .accessibilityLabel(Text(verbatim: BarPlace.notes.title))
            .accessibilityIdentifier("tab.notes")
        case .more:
            Tab(value: key) {
                stack(key) { MoreHome() }
            } label: {
                mark(String(localized: "More"), .placeMore)
            }
            .badge(model.calls(.settings) + restCalls)
            .accessibilityLabel(Text("More"))
            .accessibilityIdentifier("tab.more")
        }
    }

    @ContentBuilder
    private func mark(_ title: String, _ symbol: KodosiIcon) -> some View {
        if narrow {
            Image(icon: symbol)
        } else {
            Label(title, icon: symbol)
        }
    }

    private func stack(_ key: BarKey, @ContentBuilder first: () -> some View) -> some View {
        let navigation = Binding(get: { paths[key] ?? NavigationPath() }, set: { next in
            if next != paths[key] ?? NavigationPath() { model.push.opened = nil }
            paths[key] = next
        })
        return NavigationStack(path: navigation) {
            first().navigationDestination(for: MainTab.self) { home($0) }
        }
        .environment(\.openRoute, OpenRouteAction(in: key) { navigation.wrappedValue.append($0) })
        .tint(theme.colors.ink)
    }

    @ContentBuilder
    private func home(_ place: MainTab) -> some View {
        switch place {
        case .sessions: SessionsHome()
        case .projects: ProjectsHome()
        case .dosi: DosiHome { show($0) }
        case .machines: MachinesHome()
        case .settings: SettingsHome()
        }
    }

    private func keyed(_ place: MainTab) -> Bool {
        keys.contains(.place(place))
    }

    private var restCalls: Int {
        layout.rest.compactMap(\.place).reduce(0) { $0 + model.calls($1) }
    }

    private func settle() {
        switch key {
        case let .place(place):
            show(place)
        case .more, .notes:
            if !keys.contains(key) {
                show(.settings)
            }
        }
    }

    private func show(_ place: MainTab) {
        if keyed(place) {
            key = .place(place)
        } else {
            key = last
            paths[last] = NavigationPath([place])
        }
    }

    private func show(_ place: MainTab, pages: [some Hashable]) {
        show(place)
        if keyed(place) {
            paths[.place(place)] = NavigationPath(pages)
        } else {
            pages.forEach { paths[last, default: NavigationPath()].append($0) }
        }
    }
}

extension AppModel {
    func calls(_ place: MainTab) -> Int {
        switch place {
        case .sessions:
            return sessions.entries.count(where: \.needsYou)
        case .projects:
            return projects.invitations.count + projects.entries.count(where: \.unread)
        case .dosi:
            let questions = dosi.openQuestions.count
            return questions > 0 ? questions : dosi.unseen ? 1 : 0
        case .machines:
            return 0
        case .settings:
            return people.incoming.count + account.deviceRequests.count + (account.otherDeviceReset == nil ? 0 : 1)
        }
    }
}

private struct PresentedScreens: UIViewRepresentable {
    private final class Anchor {
        weak var view: UIView?
    }

    private let anchor = Anchor()

    func makeUIView(context _: Context) -> UIView {
        let view = UIView()
        view.isUserInteractionEnabled = false
        anchor.view = view
        return view
    }

    func updateUIView(_: UIView, context _: Context) {}

    func close() {
        guard let root = anchor.view?.window?.rootViewController, root.presentedViewController != nil else { return }
        root.dismiss(animated: false)
    }
}
