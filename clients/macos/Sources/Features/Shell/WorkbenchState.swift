import Foundation
import KodosiApp
import KodosiBridge
import Observation

/// Where the person is in the window, and what lies over it.
@Observable
final class WorkbenchState {
    enum Section {
        case sessions, projects, people, settings
    }

    /// What the person opened over the window. There is one at a time.
    enum Overlay: Equatable {
        case launcher, palette, newProject, history, machines
        case share(String), details(String), meeting(MeetingTarget), report(PersonEntry)
    }

    /// The conversation that Find in chat opens its field in.
    enum FindTarget: Equatable {
        case session(String)
        case dosi
    }

    /// What a command asks of a view that is on screen.
    enum Request: Equatable {
        case close(String)
        case find(FindTarget)
    }

    /// The sections of Settings, in the order both desktop apps show them.
    enum SettingsSection: String, CaseIterable { case general, terminal, agents, dosi, browser, documents, account, shortcuts }

    /// What the person put aside until something else happens.
    struct Dismissed {
        var deviceRequests: Set<String> = []
        var reset: String?
        var approval = false
        /// Sessions whose agent was started by hand.
        var outside: Set<String> = []
        /// The note of a session's agent.
        var notes: [String: String] = [:]
    }

    let keyboard = Keyboard()
    let stage: StageState
    let sidebar: SidebarState
    private let sessions: SessionStore

    var section: Section = .sessions {
        didSet {
            dosiCanvasShown = false
            if oldValue == .sessions || oldValue == .projects {
                workSection = oldValue
            }
            if section != oldValue {
                moved()
                keyboard.stopWriting(in: .project)
            }
        }
    }

    /// Where the work was before Settings or Friends took the window.
    private var workSection = Section.sessions
    var settingsSection: SettingsSection = .general
    var selectedProjectId: String? {
        didSet {
            if selectedProjectId != oldValue {
                keyboard.stopWriting(in: .project)
            }
            if selectedProjectId == nil, section == .projects {
                section = .sessions
            }
        }
    }

    var overlay: Overlay?
    var request: Request?
    var blocking: PersonEntry?
    var launcherFocus = 0
    var historyProvider: Provider = .claude
    var shownMachine: String?
    /// Runs when the person went to another part of the window, or to another session.
    @ObservationIgnored var moved: () -> Void = {}
    /// Runs when other sessions show. It names the ones that left the stage.
    @ObservationIgnored var restaged: (_ left: [String]) -> Void = { _ in }

    // What belongs to the account.
    @ObservationIgnored private var workspaces: [String: ProjectWorkspace] = [:]
    var dismissed = Dismissed()
    var friendDraft = ""
    var shownFriend: String?
    var focusesDeviceCode = false
    private(set) var dosiInstructions = DosiDraft(.instructions)
    private(set) var dosiMemory = DosiDraft(.memory)
    var dosiCanvasShown = false
    private(set) var dosiCanvasComputer: String?
    /// The keyboard is to go to Dosi's box, which can still be about to open.
    var dosiAsked = false

    init(defaults: UserDefaults, sessions: SessionStore) {
        self.sessions = sessions
        stage = StageState(defaults: defaults, sessions: sessions, keyboard: keyboard)
        sidebar = SidebarState(defaults: defaults, stage: stage)
        stage.reselected = { [weak self] in self?.moved() }
        stage.restaged = { [weak self] left in
            self?.closeOverlay(where: left.contains)
            self?.restaged(left)
        }
    }

    func switchAccount(_ userId: String?) {
        stage.switchAccount(userId)
        closeOverlays()
        selectedProjectId = nil
        workspaces.removeAll()
        dismissed = Dismissed()
        friendDraft = ""
        shownFriend = nil
        focusesDeviceCode = false
        dosiInstructions = DosiDraft(.instructions)
        dosiMemory = DosiDraft(.memory)
        dosiCanvasShown = false
        dosiCanvasComputer = nil
    }

    /// Follows the list of sessions. Answers with those that came back to the stage.
    func followSessions() -> [String] {
        let arrived = stage.followSessions()
        let known = { [sessions] in sessions.session($0) != nil }
        if !dismissed.outside.allSatisfy(known) { dismissed.outside = dismissed.outside.filter(known) }
        if !dismissed.notes.keys.allSatisfy(known) { dismissed.notes = dismissed.notes.filter { known($0.key) } }
        closeOverlay { !known($0) }
        for id in arrived {
            guard let before = sessions.session(id)?.restoredFrom else { continue }
            for workspace in workspaces.values where workspace.selectedTerminal == before { workspace.selectedTerminal = id }
        }
        return arrived
    }

    // MARK: Going somewhere

    /// The page of a project, as the person left it.
    func workspace(of project: String) -> ProjectWorkspace {
        if let known = workspaces[project] { return known }
        let made = ProjectWorkspace()
        workspaces[project] = made
        return made
    }

    /// The page of the project that the person chose.
    var workspace: ProjectWorkspace? {
        selectedProjectId.map(workspace(of:))
    }

    /// Shows a session among the sessions, or on the page of its project.
    func showSession(_ id: String, inProject projectId: String? = nil, picked: Bool = true) {
        guard stage.hasRoom(for: id) else { return }
        let place = projectId == nil ? Section.sessions : .projects
        let moves = section != place || projectId != nil && projectId != selectedProjectId
        section = place
        if let projectId {
            selectedProjectId = projectId
        }
        stage.show(id, picked: picked, moves: moves)
        if let projectId, stage.staged.contains(id) {
            let page = workspace(of: projectId)
            page.part = .sessions
            page.selectedTerminal = id
        }
    }

    func showFriend(_ userId: String) {
        shownFriend = userId
        section = .people
    }

    func showAccount(focusingCode: Bool = false) {
        settingsSection = .account
        section = .settings
        focusesDeviceCode = focusingCode
    }

    /// Opens Settings or Friends, or leaves it when it is already in front: the key that opened a page closes it.
    func togglePage(_ page: Section) {
        if section == page {
            leavePage()
        } else {
            section = page
        }
    }

    /// Settings and Friends give the window back to the sessions or the project that had it.
    func leavePage() {
        if section == .settings || section == .people {
            section = workSection
        }
    }

    // MARK: What lies over the window

    func showMachines(_ computer: String? = nil) {
        shownMachine = computer
        overlay = .machines
    }

    /// Closes this one only, so an answer that comes late leaves what the person opened since.
    func close(_ overlay: Overlay) {
        if self.overlay == overlay {
            self.overlay = nil
        }
    }

    func closeOverlays() {
        overlay = nil
        blocking = nil
    }

    func closeOverlay(where gone: (String) -> Bool) {
        switch overlay {
        case let .share(id) where gone(id), let .details(id) where gone(id): overlay = nil
        default: break
        }
    }

    // MARK: Dosi

    func toggleDosi() {
        if sidebar.showsDosi {
            sidebar.dosiOpen = false
        } else {
            askDosi()
        }
    }

    func askDosi() {
        sidebar.openDosi()
        keyboard.write(in: .dosi)
        dosiAsked = true
    }

    func showDosiSettings() {
        settingsSection = .dosi
        section = .settings
    }

    func showDosiCanvas(on computer: String? = nil) {
        sidebar.openDosi()
        if let computer {
            dosiCanvasComputer = computer
        }
        dosiCanvasShown = true
    }
}
