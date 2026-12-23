import Foundation
import KodosiApp
import KodosiBridge
import KodosiKit
import Observation

/// The sessions that the window shows. The runtime decides what follows from each step (`runtime/src/stage.rs`). This keeps what it
/// says, also for the next start of the app.
@Observable
final class StageState {
    enum Layout: String, Decodable {
        case single, grid
    }

    /// How a person picks a session.
    enum Pick {
        /// With a click in its tile, which decides itself what there gets the keyboard.
        case tile
        /// From elsewhere. The session shows as before, or it comes to the stage, to its place there or to the front.
        case same, moved
    }

    private(set) var staged: [String] = []
    private(set) var selected: String?
    private(set) var focused: String?
    private(set) var layout = Layout.single
    /// The session whose canvas is open.
    private(set) var canvas: String?
    private(set) var unreads: Set<String> = []
    private(set) var pins: [String] = []
    private(set) var groupUnreads = false
    var canvasArrangement = CanvasArrangement()
    /// The room for the tiles, for the size of a new terminal.
    @ObservationIgnored var room: CGSize?

    private(set) var picks = 0
    private var keysReturned = 0
    /// Grows when the selected session is to take the keyboard: the person picked it, or a box beside it gave the keyboard back.
    var keyRequest: Int { picks + keysReturned }

    /// Runs when other sessions show. It names the ones that left.
    @ObservationIgnored var restaged: (_ left: [String]) -> Void = { _ in }
    /// Runs when another session is selected.
    @ObservationIgnored var reselected: () -> Void = {}
    /// Runs when the person picked a session, which is to have the keyboard now.
    @ObservationIgnored var onPick: (String, Pick) -> Void = { _, _ in }

    private let defaults: UserDefaults
    private let sessions: SessionStore
    private let keyboard: Keyboard
    private var account: String?
    @ObservationIgnored private var rule: RuleState<Step>
    @ObservationIgnored private var saved = Saved()
    @ObservationIgnored private var keptShown = false
    @ObservationIgnored private var listed: JSONValue?

    init(defaults: UserDefaults, sessions: SessionStore, keyboard: Keyboard) {
        self.defaults = defaults
        self.sessions = sessions
        self.keyboard = keyboard
        let layout = defaults.string(forKey: "stage.layout").flatMap(Layout.init) ?? .single
        rule = RuleState("stage", first: ["layout": .string(layout.rawValue)])
        self.layout = layout
        groupUnreads = defaults.bool(forKey: "sidebar.groupUnreads")
    }

    func switchAccount(_ userId: String?) {
        let key = "stage." + (userId.map { Data($0.utf8).base64EncodedString() } ?? "local")
        account = nil
        listed = nil
        let origins = defaults.dictionary(forKey: key + ".origins") as? [String: [String: String]] ?? [:]
        step([
            "type": "account", "terminals": .strings(defaults.stringArray(forKey: key) ?? []),
            "selected": defaults.string(forKey: key + ".selected").map(JSONValue.string),
            "canvasOpen": .bool(defaults.bool(forKey: key + ".canvasOpen")),
            "origins": .object(origins.mapValues { .object($0.mapValues(JSONValue.string)) }),
            "pins": .strings(defaults.stringArray(forKey: key + ".pins") ?? []),
        ])
        account = key
    }

    /// Follows the list of sessions. Answers with those that came back to the stage.
    func followSessions() -> [String] {
        let next = JSONValue.array(sessions.entries.map {
            ["id": .string($0.id), "owner": $0.ownerUserId.map(JSONValue.string), "host": $0.hostDeviceId.map(JSONValue.string),
             "local": .bool($0.kind == .local), "hidden": .bool($0.hidden), "restoredFrom": $0.restoredFrom.map(JSONValue.string),
             "showsCanvas": .bool(sessions.canvas.showsSomething($0))]
        })
        guard listed != next else { return [] }
        let effects = step(["type": "sessions", "sessions": next])
        listed = next
        return effects.first { $0.type == .arrived }?.ids ?? []
    }

    // MARK: Showing and picking

    func hasRoom(for id: String) -> Bool {
        !step(showing(id), dry: true).contains { $0.type == .full }
    }

    /// Answers with the session that made room for this one. Only a session that the person picked takes the keyboard from the box
    /// that they write in.
    func show(_ id: String, picked: Bool, moves: Bool) -> String? {
        listed = nil
        if !picked { picks += 1 }
        let effects = picked ? pick(showing(id), moves: moves) : step(showing(id))
        return effects.first { $0.type == .madeRoom }?.id
    }

    func select(_ id: String, inTile: Bool = false) {
        pick(["type": "select", "id": .string(id)], inTile: inTile)
    }

    func select(next offset: Int) {
        guard !staged.isEmpty else { return }
        pick(["type": "step", "offset": .int(Int64(offset))])
    }

    func toggleFocus(_ id: String) {
        pick(["type": "focus", "id": .string(id)])
    }

    func move(_ id: String, to target: String) {
        pick(["type": "move", "id": .string(id), "target": .string(target)])
    }

    func dismiss(_ id: String) {
        step(["type": "dismiss", "id": .string(id)])
    }

    func keepShown() {
        guard !keptShown else { return }
        step(["type": "keepShown"])
    }

    func setLayout(_ layout: Layout) {
        step(["type": "layout", "layout": .string(layout.rawValue)])
    }

    func noteClosing(_ id: String) {
        step(["type": "closing", "id": .string(id)])
    }

    func cancelClosing(_ id: String) {
        step(["type": "notClosing", "id": .string(id)])
    }

    /// The selected session gets the keyboard back from this box, if it has it.
    func takeKeys(from box: Keyboard.Box) {
        guard keyboard.writing == box else { return }
        keyboard.stopWriting()
        keysReturned += 1
    }

    @discardableResult
    private func pick(_ asked: JSONValue, inTile: Bool = false, moves: Bool = false) -> [Step.Effect] {
        keyboard.stopWriting()
        picks += 1
        let before = (staged, selected, focused, layout, canvas)
        let effects = step(asked)
        let moved = moves || before != (staged, selected, focused, layout, canvas)
        if let selected { onPick(selected, inTile ? .tile : moved ? .moved : .same) }
        return effects
    }

    // MARK: The canvas beside a session

    func openCanvas(_ id: String, at section: CanvasSection? = nil) {
        if let session = sessions.session(id) {
            sessions.canvas.open(session, at: section)
        }
        showCanvas(id)
    }

    func showCanvas(_ id: String) {
        if let canvas, canvas != id { sessions.canvas.stopWatching(canvas) }
        step(["type": "canvas", "id": .string(id), "showsCanvas": .bool(showsCanvas(id))])
    }

    func hideCanvas() {
        step(["type": "hideCanvas"])
    }

    // MARK: The sections at the top of the sidebar

    func setGroupUnreads(_ enabled: Bool) {
        guard groupUnreads != enabled else { return }
        groupUnreads = enabled
        defaults.set(enabled, forKey: "sidebar.groupUnreads")
        if enabled {
            updateUnreads(sessions.entries.unseenIds, viewing: nil)
        } else {
            step(["type": "unreads"])
        }
    }

    func updateUnreads(_ ids: [String], viewing: String?) {
        step(["type": "unreads", "ids": .strings(ids), "viewing": viewing.map(JSONValue.string)])
    }

    func isPinned(_ id: String) -> Bool {
        pins.contains(id)
    }

    func togglePin(_ id: String) {
        step(["type": "pin", "id": .string(id), "origin": origin(of: id)])
    }

    func arrangePins(_ ids: [String]) {
        step(["type": "arrangePins", "ids": .strings(ids)])
    }

    // MARK: The rule

    private struct Step: Decodable {
        struct Shown: Decodable {
            let staged: [String]
            let selected: String?
            let focused: String?
            let layout: Layout
            let canvas: String?
            let unreads: Set<String>
            let pins: [String]
        }

        struct Effect: Decodable {
            enum Kind: String, Decodable { case madeRoom, arrived, canvasClosed, full }

            let type: Kind
            let id: String?
            let ids: [String]?
        }

        let stage: Shown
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
    }

    @ObservationIgnored var decide = runtimeRule(kodosi_stage_step)

    @discardableResult
    private func step(_ asked: JSONValue, dry: Bool = false) -> [Step.Effect] {
        guard let step = rule.take(asked, by: decide, dry: dry) else { return [] }
        guard !dry else { return step.effects }
        keptShown = asked["type"] == "keepShown"
        take(step.stage)
        for effect in step.effects where effect.type == .canvasClosed {
            effect.id.map(sessions.canvas.closeCanvas)
        }
        save(step.saved)
        return step.effects
    }

    private func take(_ next: Step.Shown) {
        let left = staged.filter { !next.staged.contains($0) }
        let restages = staged != next.staged || focused != next.focused
        let reselects = selected != next.selected
        if layout != next.layout {
            defaults.set(next.layout.rawValue, forKey: "stage.layout")
        }
        // A view draws again only for the values that are other ones.
        if staged != next.staged { staged = next.staged }
        if reselects { selected = next.selected }
        if focused != next.focused { focused = next.focused }
        if layout != next.layout { layout = next.layout }
        if canvas != next.canvas { canvas = next.canvas }
        if unreads != next.unreads { unreads = next.unreads }
        if pins != next.pins { pins = next.pins }
        if next.canvas == nil, canvasArrangement.wide { canvasArrangement.wide = false }
        if reselects { reselected() }
        if restages { restaged(left) }
    }

    private func save(_ next: Saved) {
        guard saved != next else { return }
        saved = next
        guard let key = account else { return }
        defaults.set(next.terminals, forKey: key)
        defaults.set(next.origins, forKey: key + ".origins")
        defaults.set(next.selected, forKey: key + ".selected")
        defaults.set(next.canvasOpen, forKey: key + ".canvasOpen")
        defaults.set(next.pins, forKey: key + ".pins")
    }

    private func showing(_ id: String) -> JSONValue {
        ["type": "show", "id": .string(id), "origin": origin(of: id), "showsCanvas": .bool(showsCanvas(id))]
    }

    private func showsCanvas(_ id: String) -> Bool {
        sessions.session(id).map(sessions.canvas.showsSomething) == true
    }

    private func origin(of id: String) -> JSONValue {
        let session = sessions.session(id)
        return ["owner": session?.ownerUserId.map(JSONValue.string), "host": session?.hostDeviceId.map(JSONValue.string)]
    }
}
