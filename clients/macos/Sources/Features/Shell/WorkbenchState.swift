import Foundation
import KodosiApp
import KodosiBridge
import KodosiKit
import Observation

@Observable
final class WorkbenchState {
    enum Section {
        case sessions, projects, people, settings
    }

    enum StageLayout: String, Decodable {
        case single, grid
    }

    /// What the runtime says that the window shows.
    struct Stage: Decodable, Equatable {
        var staged: [String] = []
        var selected: String?
        var focused: String?
        var layout = StageLayout.single
        /// The session whose canvas is open.
        var canvas: String?
        var unreads: Set<String> = []
        var pins: [String] = []
        var folderOrder: [String] = []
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

    /// How a person picks a session.
    enum Pick {
        /// With a click in its tile, which decides itself what there gets the keyboard.
        case tile
        /// From elsewhere. The session shows as before, or it comes to the stage, to its place there or to the front.
        case same, moved
    }

    /// What a command asks of a view that is on screen.
    enum Request: Equatable {
        case close(String)
        case find(FindTarget)
    }

    /// The sections of Settings, in the order both desktop apps show them.
    enum SettingsSection: String, CaseIterable { case general, terminal, agents, dosi, browser, documents, account, shortcuts }

    static let sidebarWidths: ClosedRange<CGFloat> = 220 ... 380
    static let dosiWidths: ClosedRange<CGFloat> = 340 ... 640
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
    private(set) var dosiInstructions = DosiDraft(.instructions)
    private(set) var dosiMemory = DosiDraft(.memory)
    private(set) var stage = Stage()
    var selectedSessionId: String? { stage.selected }
    var stagedSessionIds: [String] { stage.staged }
    var focusedSessionId: String? { stage.focused }
    var canvasSessionId: String? { stage.canvas }
    var stageLayout: StageLayout { stage.layout }
    var unreadSection: Set<String> { stage.unreads }
    var pinnedSessionIds: [String] { stage.pins }
    var folderOrder: [String] { stage.folderOrder }
    /// Runs when other sessions show, and when the person goes to another part of the window.
    @ObservationIgnored var restaged: () -> Void = {}
    @ObservationIgnored var moved: () -> Void = {}
    /// Runs when the person picked a session, which is to have the keyboard now.
    @ObservationIgnored var onPick: (String, Pick) -> Void = { _, _ in }

    private(set) var picks = 0
    private var keysReturned = 0
    /// Grows when the selected session is to take the keyboard: the person picked it, or Dosi closed with the keyboard.
    var keyRequest: Int { picks + keysReturned }
    @ObservationIgnored var tileRoom: CGSize?
    var request: Request?
    let keyboard = Keyboard()
    var canvasWide = false
    var canvasWidth: CGFloat?
    var overlay: Overlay?
    var historyProvider: Provider = .claude
    var shownMachine: String?
    var blocking: PersonEntry?
    var friendDraft = ""
    var shownFriend: String?
    private(set) var groupUnreads = false
    var launcherFocus = 0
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

    var dismissedDeviceRequests: Set<String> = []
    var dismissedReset: String?
    var notedOutside: Set<String> = []
    var dismissedNotes: [String: String] = [:]
    var approvalNoticeDismissed = false
    var focusesDeviceCode = false
    var sidebarCollapsed = false {
        willSet { if newValue { returnKeys() } }
        didSet {
            defaults.set(sidebarCollapsed, forKey: "sidebar.collapsed")
        }
    }

    var projectsCollapsed = false {
        didSet {
            if projectsCollapsed != oldValue {
                defaults.set(projectsCollapsed, forKey: "sidebar.projects.collapsed")
            }
        }
    }

    var dosiOpen = false {
        willSet { if !newValue { returnKeys() } }
        didSet { defaults.set(dosiOpen, forKey: "dosi.open") }
    }

    var dosiCanvasShown = false
    var dosiCanvasComputer: String?
    /// The keyboard is to go to Dosi's box, which can still be about to open.
    var dosiAsked = false

    var dosiOn = true {
        didSet {
            if !dosiOn {
                dosiOpen = false
            }
        }
    }

    private(set) var sidebarWidth: CGFloat = Metrics.sidebarWidth
    private(set) var dosiWidth: CGFloat = Metrics.dosiWidth

    private let defaults: UserDefaults
    private let canvas: CanvasStore
    private var accountKey: String?
    @ObservationIgnored private var rule: RuleState<Step>
    @ObservationIgnored private var saved = Saved()
    @ObservationIgnored private var keptShown = false
    private var known: [String: Session] = [:]
    @ObservationIgnored private var listed: JSONValue?

    init(defaults: UserDefaults, canvas: CanvasStore = CanvasStore(commands: CommandSink())) {
        self.defaults = defaults
        self.canvas = canvas
        let layout = defaults.string(forKey: "stage.layout").flatMap(StageLayout.init) ?? .single
        rule = RuleState("stage", first: ["layout": .string(layout.rawValue)])
        stage.layout = layout
        sidebarCollapsed = defaults.bool(forKey: "sidebar.collapsed")
        projectsCollapsed = defaults.bool(forKey: "sidebar.projects.collapsed")
        groupUnreads = defaults.bool(forKey: "sidebar.groupUnreads")
        dosiOpen = defaults.bool(forKey: "dosi.open")
        if let width = defaults.object(forKey: "sidebar.width") as? Double {
            sidebarWidth = CGFloat(width).clamped(to: Self.sidebarWidths)
        }
        if let width = defaults.object(forKey: "dosi.width") as? Double {
            dosiWidth = CGFloat(width).clamped(to: Self.dosiWidths)
        }
    }

    var shownSidebarWidth: CGFloat {
        sidebarCollapsed ? Metrics.sidebarRailWidth : dosiOpen ? dosiWidth : sidebarWidth
    }

    var foldPlace: FoldPlace {
        sidebarCollapsed ? .rail : .row
    }

    func showsChat(_ session: RuntimeSession) -> Bool {
        session.isConnected && session.shownFace == .chat
    }

    func resizeSidebar(to width: CGFloat) {
        if dosiOpen {
            dosiWidth = width.clamped(to: Self.dosiWidths)
            defaults.set(Double(dosiWidth), forKey: "dosi.width")
        } else {
            sidebarWidth = width.clamped(to: Self.sidebarWidths)
            defaults.set(Double(sidebarWidth), forKey: "sidebar.width")
        }
    }

    @discardableResult
    private func pick(_ asked: JSONValue, inTile: Bool = false, moves: Bool = false) -> [Step.Effect] {
        keyboard.stopWriting()
        picks += 1
        let before = stage
        let effects = step(asked)
        if let id = stage.selected { onPick(id, inTile ? .tile : moves || stage != before ? .moved : .same) }
        return effects
    }

    private func returnKeys() {
        guard keyboard.writing == .dosi else { return }
        keyboard.stopWriting()
        keysReturned += 1
    }

    func selectSession(_ id: String, inTile: Bool = false) {
        pick(["type": "select", "id": .string(id)], inTile: inTile)
    }

    func keepShown() {
        guard !keptShown else { return }
        step(["type": "keepShown"])
    }

    func showFriend(_ userId: String) {
        shownFriend = userId
        section = .people
    }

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

    private func closeOverlay(where gone: (String) -> Bool) {
        switch overlay {
        case let .share(id) where gone(id), let .details(id) where gone(id): overlay = nil
        default: break
        }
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

    func showAccount(focusingCode: Bool = false) {
        settingsSection = .account
        section = .settings
        focusesDeviceCode = focusingCode
    }

    func hasRoom(for id: String) -> Bool {
        !step(showing(id), dry: true).contains { $0.type == .full }
    }

    /// Only a session that the person picked takes the keyboard from the box they write in.
    @discardableResult
    func showSession(_ id: String, inProject projectId: String? = nil, picked: Bool = true) -> String? {
        guard hasRoom(for: id) else { return nil }
        listed = nil
        let place = projectId == nil ? Section.sessions : .projects
        let moves = section != place || projectId != nil && projectId != selectedProjectId
        section = place
        if let projectId {
            selectedProjectId = projectId
        }
        if !picked { picks += 1 }
        let effects = picked ? pick(showing(id), moves: moves) : step(showing(id))
        return effects.first { $0.type == .madeRoom }?.id
    }

    private func showing(_ id: String) -> JSONValue {
        ["type": "show", "id": .string(id), "origin": origin(of: id),
         "showsCanvas": .bool(session(id).map(canvas.showsSomething) == true)]
    }

    private func origin(of id: String) -> JSONValue {
        ["owner": session(id)?.ownerUserId.map(JSONValue.string), "host": session(id)?.hostDeviceId.map(JSONValue.string)]
    }

    func dismissSession(_ id: String) {
        step(["type": "dismiss", "id": .string(id)])
    }

    func selectAdjacentSession(offset: Int) {
        guard !stagedSessionIds.isEmpty else { return }
        pick(["type": "step", "offset": .int(Int64(offset))])
    }

    func setStageLayout(_ layout: StageLayout) {
        step(["type": "layout", "layout": .string(layout.rawValue)])
    }

    func toggleFocus(_ id: String) {
        pick(["type": "focus", "id": .string(id)])
    }

    func noteClosing(_ id: String) {
        step(["type": "closing", "id": .string(id)])
    }

    func cancelClosing(_ id: String) {
        step(["type": "notClosing", "id": .string(id)])
    }

    func closeOverlays() {
        overlay = nil
        blocking = nil
    }

    func switchAccount(_ userId: String?) {
        let key = "stage." + (userId.map { Data($0.utf8).base64EncodedString() } ?? "local")
        accountKey = nil
        known = [:]
        listed = nil
        let origins = defaults.dictionary(forKey: key + ".origins") as? [String: [String: String]] ?? [:]
        step([
            "type": "account", "terminals": .strings(defaults.stringArray(forKey: key) ?? []),
            "selected": defaults.string(forKey: key + ".selected").map(JSONValue.string),
            "canvasOpen": .bool(defaults.bool(forKey: key + ".canvasOpen")),
            "origins": .object(origins.mapValues { .object($0.mapValues(JSONValue.string)) }),
            "pins": .strings(defaults.stringArray(forKey: key + ".pins") ?? []),
            "folderOrder": .strings(defaults.stringArray(forKey: key + ".folders") ?? []),
        ])
        accountKey = key
        closeOverlays()
        selectedProjectId = nil
        friendDraft = ""
        shownFriend = nil
        dosiInstructions = DosiDraft(.instructions)
        dosiMemory = DosiDraft(.memory)
        dismissedDeviceRequests = []
        dismissedReset = nil
        notedOutside = []
        dismissedNotes = [:]
        approvalNoticeDismissed = false
        focusesDeviceCode = false
        dosiCanvasShown = false
        dosiCanvasComputer = nil
    }

    @Observable
    fileprivate final class Session {
        var value: RuntimeSession

        init(_ value: RuntimeSession) {
            self.value = value
        }
    }

    func session(_ id: String) -> RuntimeSession? {
        known[id]?.value
    }

    func index(_ sessions: [RuntimeSession]) {
        for session in sessions {
            if let existing = known[session.id] {
                if existing.value != session {
                    existing.value = session
                }
            } else {
                known[session.id] = Session(session)
            }
        }
        if known.count != sessions.count {
            let ids = Set(sessions.map(\.id))
            known = known.filter { ids.contains($0.key) }
        }
    }

    func setGroupUnreads(_ enabled: Bool, sessions: [RuntimeSession]) {
        guard groupUnreads != enabled else { return }
        groupUnreads = enabled
        defaults.set(enabled, forKey: "sidebar.groupUnreads")
        if enabled {
            updateUnreads(sessions.unseenIds, viewing: nil)
        } else {
            step(["type": "unreads"])
        }
    }

    func updateUnreads(_ ids: [String], viewing: String?) {
        step(["type": "unreads", "ids": .strings(ids), "viewing": viewing.map(JSONValue.string)])
    }

    /// Follows the list of sessions. Answers with those that came back to the stage.
    func reconcile(_ sessions: [RuntimeSession]) -> [String] {
        let next = JSONValue.array(sessions.map {
            ["id": .string($0.id), "owner": $0.ownerUserId.map(JSONValue.string), "host": $0.hostDeviceId.map(JSONValue.string),
             "local": .bool($0.kind == .local), "hidden": .bool($0.hidden), "restoredFrom": $0.restoredFrom.map(JSONValue.string),
             "showsCanvas": .bool(canvas.showsSomething($0))]
        })
        guard listed != next else { return [] }
        let effects = step(["type": "sessions", "sessions": next])
        listed = next
        notedOutside.formIntersection(known.keys)
        dismissedNotes = dismissedNotes.filter { known[$0.key] != nil }
        closeOverlay { known[$0] == nil }
        return effects.first { $0.type == .arrived }?.ids ?? []
    }

    func isPinned(_ id: String) -> Bool {
        pinnedSessionIds.contains(id)
    }

    func togglePin(_ id: String) {
        step(["type": "pin", "id": .string(id), "origin": origin(of: id)])
    }

    func arrangePins(_ ids: [String]) {
        step(["type": "arrangePins", "ids": .strings(ids)])
    }

    func arrangeFolders(_ keys: [String]) {
        step(["type": "arrangeFolders", "keys": .strings(keys)])
    }

    private struct Step: Decodable {
        struct Effect: Decodable {
            enum Kind: String, Decodable { case madeRoom, arrived, canvasClosed, full }

            let type: Kind
            let id: String?
            let ids: [String]?
        }

        let stage: Stage
        let effects: [Effect]
        let saved: Saved
    }

    /// What the next start of the app needs of the stage.
    private struct Saved: Decodable, Equatable {
        var terminals: [String] = []
        var origins: [String: [String: String]] = [:]
        var selected: String?
        var canvasOpen = false
        var pins: [String] = []
        var folderOrder: [String] = []
    }

    /// The runtime's rule for the stage (`runtime/src/stage.rs`).
    @ObservationIgnored var stageStep = runtimeRule(kodosi_stage_step)

    @discardableResult
    private func step(_ asked: JSONValue, dry: Bool = false) -> [Step.Effect] {
        guard let step = rule.take(asked, by: stageStep, dry: dry) else { return [] }
        guard !dry else { return step.effects }
        keptShown = asked["type"] == "keepShown"
        show(step.stage)
        for effect in step.effects where effect.type == .canvasClosed {
            effect.id.map(canvas.closeCanvas)
        }
        save(step.saved)
        return step.effects
    }

    private func show(_ next: Stage) {
        let before = stage
        guard before != next else { return }
        stage = next
        if before.layout != next.layout {
            defaults.set(next.layout.rawValue, forKey: "stage.layout")
        }
        if next.canvas == nil {
            canvasWide = false
        }
        closeOverlay { before.staged.contains($0) && !next.staged.contains($0) }
        if before.selected != next.selected { moved() }
        if before.staged != next.staged || before.focused != next.focused { restaged() }
    }

    private func save(_ next: Saved) {
        guard saved != next else { return }
        saved = next
        guard let key = accountKey else { return }
        defaults.set(next.terminals, forKey: key)
        defaults.set(next.origins, forKey: key + ".origins")
        defaults.set(next.selected, forKey: key + ".selected")
        defaults.set(next.canvasOpen, forKey: key + ".canvasOpen")
        defaults.set(next.pins, forKey: key + ".pins")
        defaults.set(next.folderOrder, forKey: key + ".folders")
    }
}

extension WorkbenchState {
    func moveStaged(_ id: String, to target: String) {
        pick(["type": "move", "id": .string(id), "target": .string(target)])
    }

    func openCanvas(_ id: String, at section: CanvasSection? = nil) {
        if let session = session(id) {
            canvas.open(session, at: section)
        }
        showCanvas(id)
    }

    func showCanvas(_ id: String) {
        if let canvasSessionId, canvasSessionId != id { canvas.stopWatching(canvasSessionId) }
        step(["type": "canvas", "id": .string(id), "showsCanvas": .bool(session(id).map(canvas.showsSomething) == true)])
    }

    func hideCanvas() {
        step(["type": "hideCanvas"])
    }
}

extension WorkbenchState {
    func openDosi() {
        guard dosiOn else { return }
        sidebarCollapsed = false
        dosiOpen = true
    }

    func closeDosi() {
        dosiOpen = false
    }

    func toggleDosi() {
        if dosiOpen, !sidebarCollapsed {
            closeDosi()
        } else {
            askDosi()
        }
    }

    func showDosiSettings() {
        settingsSection = .dosi
        section = .settings
    }

    func showDosiCanvas(on computer: String? = nil) {
        guard dosiOn else { return }
        openDosi()
        if let computer {
            dosiCanvasComputer = computer
        }
        dosiCanvasShown = true
    }

    func askDosi() {
        openDosi()
        guard dosiOpen else { return }
        keyboard.write(in: .dosi)
        dosiAsked = true
    }
}
