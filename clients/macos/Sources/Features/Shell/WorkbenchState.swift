import Foundation
import KodosiBridge
import KodosiKit
import Observation

struct LauncherRequest: Equatable {
    let id = UUID()
    var projectId: String?
}

struct LauncherDraft: Equatable {
    enum Target: Equatable {
        case local
        case remote(String)
    }

    var target: Target?
    var prompt = ""
    var command = ""
    var folder: String?
    var remoteFolders: [String: String] = [:]

    func computer(preferred: String?, online: [MyDeviceEntry]) -> String? {
        switch target {
        case .local: nil
        case let .remote(id): id
        case nil: preferred.flatMap { id in online.contains { $0.deviceId == id } ? id : nil }
        }
    }

    mutating func select(_ computer: String?) {
        target = computer.map(Target.remote) ?? .local
    }

    mutating func releaseEmptyTarget() {
        guard case let .remote(id) = target, prompt.isEmpty, command.isEmpty, remoteFolders[id] == nil else { return }
        target = nil
    }
}

@Observable
final class WorkbenchState {
    enum Section {
        case sessions, projects, people, settings
    }

    enum StageLayout: String {
        case single, grid
    }

    /// What the person opened over the window. There is one at a time.
    enum Overlay: Equatable {
        case launcher(LauncherRequest), palette, newProject, history, machines
        case share(String), details(String), meeting(MeetingTarget), report(ReportTarget)
    }

    /// A message box beside the sessions.
    enum MessageBox {
        case dosi, project
    }

    /// The conversation that Find in chat opens its field in.
    enum FindTarget: Equatable {
        case session(String)
        case dosi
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
                stopWriting(in: .project)
            }
        }
    }

    /// Where the work was before Settings or Friends took the window.
    private var workSection = Section.sessions

    var settingsSection: SettingsSection = .general
    private(set) var dosiInstructions = DosiDraft(.instructions)
    private(set) var dosiMemory = DosiDraft(.memory)
    private(set) var selectedSessionId: String?

    private(set) var picks = 0
    private var keysReturned = 0
    /// Grows when the selected session is to take the keyboard: the person picked it, or Dosi closed with the keyboard.
    var keyRequest: Int { picks + keysReturned }
    private(set) var stagedSessionIds: [String] = []
    @ObservationIgnored var tileRoom: CGSize?
    var closeRequest: String?
    var findRequest: FindTarget?
    var stageTakesKeys = true
    /// The box that the person writes in. A session takes the keyboard from it only when the person picks one, and
    /// after a sheet the box gets the keyboard back.
    private(set) var writing: MessageBox?
    private(set) var canvasSessionId: String?
    var canvasWide = false
    var canvasWidth: CGFloat?
    private(set) var stageLayout: StageLayout = .single
    private(set) var focusedSessionId: String?
    var overlay: Overlay?
    var historyProvider: Provider = .claude
    var shownMachine: String?
    var blocking: BlockTarget?
    var friendDraft = ""
    var shownFriend: String?
    private(set) var groupUnreads = false
    private(set) var unreadSection: Set<String> = []
    private(set) var pinnedSessionIds: [String] = []
    private(set) var folderOrder: [String] = []
    var launcherDraft = LauncherDraft() {
        didSet {
            if launcherDraft != oldValue { launcherRevision += 1 }
        }
    }

    @ObservationIgnored private(set) var launcherRevision = 0
    var launcherFocus = 0
    var selectedProjectId: String? {
        didSet {
            if selectedProjectId != oldValue {
                stopWriting(in: .project)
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
    @ObservationIgnored private var stage = Data()
    @ObservationIgnored private var saved: NSDictionary = [:]
    @ObservationIgnored private var keptShown = false
    private var known: [String: Session] = [:]
    @ObservationIgnored private var listed: [Listed]?

    init(defaults: UserDefaults, canvas: CanvasStore = CanvasStore(commands: CommandSink())) {
        self.defaults = defaults
        self.canvas = canvas
        stageLayout = defaults.string(forKey: "stage.layout").flatMap(StageLayout.init) ?? .single
        stage = Data(#"{"layout":"\#(stageLayout.rawValue)"}"#.utf8)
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

    func finishLaunch(revision: Int, on computer: String?, agent: Bool) {
        guard revision == launcherRevision else { return }
        var next = launcherDraft
        if agent { next.prompt = "" } else { next.command = "" }
        if next.command.isEmpty, next.prompt.isEmpty {
            launcherDraft = LauncherDraft()
        } else {
            next.select(computer)
            launcherDraft = next
        }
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

    func write(in box: MessageBox) {
        if writing != box {
            writing = box
        }
    }

    func stopWriting(in box: MessageBox? = nil) {
        if writing != nil, box == nil || writing == box {
            writing = nil
        }
    }

    private func pick() {
        stopWriting()
        picks += 1
    }

    private func returnKeys() {
        guard writing == .dosi else { return }
        writing = nil
        keysReturned += 1
    }

    func selectSession(_ id: String) {
        pick()
        step(["type": "select", "id": id])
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

    var launcher: LauncherRequest? {
        if case let .launcher(request) = overlay { request } else { nil }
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
        !step(showing(id), dry: true).contains { $0["type"] as? String == "full" }
    }

    /// Only a session that the person picked takes the keyboard from the box they write in.
    @discardableResult
    func showSession(_ id: String, inProject projectId: String? = nil, picked: Bool = true) -> String? {
        guard hasRoom(for: id) else { return nil }
        listed = nil
        section = projectId == nil ? .sessions : .projects
        if let projectId {
            selectedProjectId = projectId
        }
        if picked {
            pick()
        } else {
            picks += 1
        }
        return step(showing(id)).first { $0["type"] as? String == "madeRoom" }?["id"] as? String
    }

    private func showing(_ id: String) -> [String: Any] {
        ["type": "show", "id": id, "origin": origin(of: id), "showsCanvas": session(id).map(canvas.showsSomething) == true]
    }

    private func origin(of id: String) -> [String: Any] {
        ["owner": session(id)?.ownerUserId as Any? ?? NSNull(), "host": session(id)?.hostDeviceId as Any? ?? NSNull()]
    }

    func dismissSession(_ id: String) {
        step(["type": "dismiss", "id": id])
    }

    func selectAdjacentSession(offset: Int) {
        guard !stagedSessionIds.isEmpty else { return }
        pick()
        step(["type": "step", "offset": offset])
    }

    func setStageLayout(_ layout: StageLayout) {
        step(["type": "layout", "layout": layout.rawValue])
    }

    func toggleFocus(_ id: String) {
        pick()
        step(["type": "focus", "id": id])
    }

    func noteClosing(_ id: String) {
        step(["type": "closing", "id": id])
    }

    func cancelClosing(_ id: String) {
        step(["type": "notClosing", "id": id])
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
        step([
            "type": "account", "terminals": defaults.stringArray(forKey: key) ?? [],
            "selected": defaults.string(forKey: key + ".selected") as Any? ?? NSNull(),
            "canvasOpen": defaults.bool(forKey: key + ".canvasOpen"),
            "origins": defaults.dictionary(forKey: key + ".origins") as? [String: [String: String]] ?? [:],
            "pins": defaults.stringArray(forKey: key + ".pins") ?? [],
            "folderOrder": defaults.stringArray(forKey: key + ".folders") ?? [],
        ])
        accountKey = key
        closeOverlays()
        selectedProjectId = nil
        friendDraft = ""
        shownFriend = nil
        dosiInstructions = DosiDraft(.instructions)
        dosiMemory = DosiDraft(.memory)
        launcherDraft = LauncherDraft()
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

    private struct Listed: Encodable, Equatable {
        let id: String
        let owner: String?
        let host: String?
        let local: Bool
        let hidden: Bool
        let restoredFrom: String?
        let showsCanvas: Bool
    }

    private struct Listing: Encodable {
        let type = "sessions"
        let sessions: [Listed]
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
        step(["type": "unreads", "ids": ids, "viewing": viewing as Any? ?? NSNull()])
    }

    func reconcile(_ sessions: [RuntimeSession]) -> [String] {
        let next = sessions.map {
            Listed(id: $0.id, owner: $0.ownerUserId, host: $0.hostDeviceId, local: $0.kind == .local,
                   hidden: $0.hidden, restoredFrom: $0.restoredFrom, showsCanvas: canvas.showsSomething($0))
        }
        guard listed != next, let data = try? JSONEncoder().encode(Listing(sessions: next)) else { return [] }
        let effects = apply(data, listing: next)
        notedOutside.formIntersection(known.keys)
        dismissedNotes = dismissedNotes.filter { known[$0.key] != nil }
        closeOverlay { known[$0] == nil }
        return effects.first { $0["type"] as? String == "arrived" }?["ids"] as? [String] ?? []
    }

    func isPinned(_ id: String) -> Bool {
        pinnedSessionIds.contains(id)
    }

    func togglePin(_ id: String) {
        step(["type": "pin", "id": id, "origin": origin(of: id)])
    }

    func arrangePins(_ ids: [String]) {
        step(["type": "arrangePins", "ids": ids])
    }

    func arrangeFolders(_ keys: [String]) {
        step(["type": "arrangeFolders", "keys": keys])
    }

    @ObservationIgnored var stageStep: @MainActor (Data, Data) -> Data? = WorkbenchState.runtimeStageStep

    private static func runtimeStageStep(_ before: Data, _ action: Data) -> Data? {
        runtimeAnswer(first: 16384) { out, capacity in
            before.withUnsafeBytes { before in
                action.withUnsafeBytes { asked in
                    kodosi_stage_step(before.bindMemory(to: UInt8.self).baseAddress, UInt(before.count),
                                      asked.bindMemory(to: UInt8.self).baseAddress, UInt(asked.count), out, capacity)
                }
            }
        }
    }

    @discardableResult
    private func step(_ asked: [String: Any], dry: Bool = false) -> [[String: Any]] {
        guard let action = try? JSONSerialization.data(withJSONObject: asked) else { return [] }
        return apply(action, dry: dry, keeping: asked["type"] as? String == "keepShown")
    }

    private func apply(_ action: Data, dry: Bool = false, keeping: Bool = false, listing: [Listed]? = nil) -> [[String: Any]] {
        guard let raw = stageStep(stage, action),
              let reply = try? JSONSerialization.jsonObject(with: raw) as? [String: Any],
              let next = reply["stage"] as? [String: Any], let stepped = try? JSONSerialization.data(withJSONObject: next)
        else { return [] }
        let effects = reply["effects"] as? [[String: Any]] ?? []
        guard !dry else { return effects }
        stage = stepped
        if let listing {
            listed = listing
        }
        keptShown = keeping
        show(next)
        for effect in effects where effect["type"] as? String == "canvasClosed" {
            (effect["id"] as? String).map(canvas.closeCanvas)
        }
        if let saved = reply["saved"] as? [String: Any] {
            save(saved)
        }
        return effects
    }

    private func show(_ next: [String: Any]) {
        let staged = next["staged"] as? [String] ?? []
        let left = stagedSessionIds.filter { !staged.contains($0) }
        if stagedSessionIds != staged {
            stagedSessionIds = staged
        }
        let layout = (next["layout"] as? String).flatMap(StageLayout.init) ?? .single
        if stageLayout != layout {
            stageLayout = layout
            defaults.set(layout.rawValue, forKey: "stage.layout")
        }
        let (selected, focused, open) = (next["selected"] as? String, next["focused"] as? String, next["canvas"] as? String)
        if selectedSessionId != selected {
            selectedSessionId = selected
        }
        if focusedSessionId != focused {
            focusedSessionId = focused
        }
        if canvasSessionId != open {
            canvasSessionId = open
        }
        if open == nil, canvasWide {
            canvasWide = false
        }
        let unreads = Set(next["unreads"] as? [String] ?? [])
        if unreadSection != unreads {
            unreadSection = unreads
        }
        let pins = next["pins"] as? [String] ?? []
        if pinnedSessionIds != pins {
            pinnedSessionIds = pins
        }
        let folders = next["folderOrder"] as? [String] ?? []
        if folderOrder != folders {
            folderOrder = folders
        }
        closeOverlay(where: left.contains)
    }

    private func save(_ saved: [String: Any]) {
        let before = self.saved
        self.saved = saved as NSDictionary
        guard let accountKey else { return }
        for (field, suffix) in [
            ("terminals", ""), ("pins", ".pins"), ("folderOrder", ".folders"),
            ("origins", ".origins"), ("selected", ".selected"), ("canvasOpen", ".canvasOpen"),
        ] {
            guard let value = self.saved[field] as? NSObject, !value.isEqual(before[field]) else { continue }
            defaults.set(value is NSNull ? nil : value, forKey: accountKey + suffix)
        }
    }
}

extension WorkbenchState {
    func moveStaged(_ id: String, to target: String) {
        pick()
        step(["type": "move", "id": id, "target": target])
    }

    func openCanvas(_ id: String, at section: CanvasSection? = nil) {
        if let session = session(id) {
            canvas.open(session, at: section)
        }
        showCanvas(id)
    }

    func showCanvas(_ id: String) {
        if let canvasSessionId, canvasSessionId != id { canvas.stopWatching(canvasSessionId) }
        step(["type": "canvas", "id": id, "showsCanvas": session(id).map(canvas.showsSomething) == true])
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
        write(in: .dosi)
        dosiAsked = true
    }
}
