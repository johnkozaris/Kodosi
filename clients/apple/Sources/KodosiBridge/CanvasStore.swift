import Foundation
import KodosiKit
import Observation

@MainActor
@Observable
public final class CanvasStore {
    /// What the runtime's canvas view says to draw for one session.
    private struct Drawn: Equatable {
        let current: String?
        let kinds: [CanvasSection]
        let new: Set<String>
        let shelf: Bool
        let opening: Bool

        init(_ drawn: [String: Any]) {
            current = drawn["current"] as? String
            kinds = (drawn["kinds"] as? [String] ?? []).compactMap(CanvasSection.init)
            new = Set(drawn["new"] as? [String] ?? [])
            shelf = drawn["shelf"] as? Bool ?? false
            opening = drawn["opening"] as? Bool ?? false
        }
    }

    private struct Observed: Equatable {
        let canvas: Canvas?
        let connected: Bool
    }

    struct FeedState {
        let offline: Bool
        let browser: CanvasBrowser.State?
        let problem: String?
        let screen: Bool?

        init(_ session: RuntimeSession) {
            offline = session.hostOffline
            browser = session.canvas?.browser?.state
            problem = session.canvas?.browser?.problem
            screen = session.canvas?.screen?.shared
        }
    }

    private struct Stored: Hashable {
        let session: String
        let key: String
        let revision: UInt64
    }

    private struct Reading {
        let task: Task<(UInt64, Data), any Error>
        var readers = 1
    }

    private struct Answer: Decodable {
        let answer: String
        let key: String?
        let revision: UInt64?
        let offset: UInt64?
        let total: UInt64?
        let data: String?
    }

    private static let mostStoredBytes = 64 * 1024 * 1024

    private let commands: CommandSink
    private let videoPipes: VideoPipes
    private var drawn: [String: Drawn] = [:]
    /// Each session's canvas view, kept as the runtime gave it.
    @ObservationIgnored private var views: [String: Data] = [:]
    @ObservationIgnored private var observed: [String: Observed] = [:]
    public private(set) var reads: [String: Double] = [:]
    private let started: UInt64
    @ObservationIgnored private var stored: [Stored: Data] = [:]
    @ObservationIgnored private var storedOrder: [Stored] = []
    @ObservationIgnored private var reading: [Stored: Reading] = [:]
    @ObservationIgnored private var feeds: [String: BrowserFeed] = [:]
    @ObservationIgnored private var screens: [String: ScreenFeed] = [:]
    private var desktops: [String: DesktopControl] = [:]
    @ObservationIgnored private var seen: [String: FeedState] = [:]
    @ObservationIgnored private var chats: [String: SessionChat] = [:]
    @ObservationIgnored private let documents = NSHashTable<DocumentLink>.weakObjects()
    @ObservationIgnored var hot = false {
        didSet {
            guard hot != oldValue else { return }
            for feed in feeds.values {
                feed.sendSize()
            }
            for screen in screens.values {
                screen.sendSize()
            }
            for desktop in desktops.values where desktop.watching {
                desktop.feed.sendSize()
            }
        }
    }

    #if os(iOS)
        @ObservationIgnored private var heat: any NSObjectProtocol?
    #endif
    @ObservationIgnored private let pressure = DispatchSource.makeMemoryPressureSource(eventMask: [.warning, .critical], queue: .main)

    public init(commands: CommandSink, videoPipes: VideoPipes = VideoPipes(),
                started: UInt64 = UInt64(Date.now.timeIntervalSince1970 * 1000))
    {
        self.commands = commands
        self.videoPipes = videoPipes
        self.started = started
        #if os(iOS)
            hot = Self.heated
            heat = NotificationCenter.default.addObserver(
                forName: ProcessInfo.thermalStateDidChangeNotification, object: nil, queue: .main,
            ) { [weak self] _ in
                MainActor.assumeIsolated { self?.hot = Self.heated }
            }
        #endif
        pressure.setEventHandler { [weak self] in
            MainActor.assumeIsolated { self?.releaseCachedContent() }
        }
        pressure.resume()
    }

    isolated deinit {
        pressure.cancel()
        #if os(iOS)
            if let heat {
                NotificationCenter.default.removeObserver(heat)
            }
        #endif
    }

    #if os(iOS)
        private static var heated: Bool {
            [.serious, .critical].contains(ProcessInfo.processInfo.thermalState)
        }
    #endif

    private func releaseCachedContent() {
        stored.removeAll()
        storedOrder.removeAll()
        for chat in chats.values {
            chat.releaseIdleHistory()
        }
        for feed in feeds.values {
            feed.still = nil
        }
        for screen in screens.values {
            screen.still = nil
        }
        for desktop in desktops.values {
            desktop.feed.still = nil
        }
    }

    func browser(of session: String) -> DocumentLink {
        video(CanvasShown.browserKey, of: session)
    }

    func screen(of session: String, window: Bool = false) -> DocumentLink {
        video(window ? "desktop-window" : CanvasShown.screenKey, of: session)
    }

    private func video(_ key: String, of session: String) -> DocumentLink {
        let link = DocumentLink(commands: commands, session: session, key: key, videoPipes: videoPipes)
        documents.add(link)
        return link
    }

    func chatLink(of session: String) -> DocumentLink {
        let link = DocumentLink(commands: commands, session: session, key: Self.chatKey)
        documents.add(link)
        return link
    }

    private static let chatKey = "chat"

    public func chat(_ session: String) -> SessionChat {
        if let chat = chats[session] {
            return chat
        }
        let chat = SessionChat(store: self, session: session)
        chats[session] = chat
        return chat
    }

    func draftCommands(for chat: SessionChat) -> CommandSink? {
        chats[chat.session] === chat ? commands : nil
    }

    public func document(_ item: CanvasItem, in session: String) -> DocumentLink {
        let link = DocumentLink(commands: commands, session: session, key: item.key)
        documents.add(link)
        return link
    }

    public func receive(_ event: RuntimeEvent) {
        for link in documents.allObjects {
            link.receive(event)
        }
    }

    public func renewPipes() {
        for link in documents.allObjects {
            link.renewAfterLoss()
        }
    }

    public func observe(_ sessions: [RuntimeSession]) {
        seen = Dictionary(sessions.lazy.map { ($0.id, FeedState($0)) }) { _, last in last }
        let ids = Set(seen.keys)
        for id in desktops.keys where !ids.contains(id) {
            desktops.removeValue(forKey: id)?.retire()
        }
        for session in sessions {
            guard let control = desktops[session.id] else { continue }
            if !session.isOwner || !session.isConnected || session.incarnationId != control.incarnation {
                desktops.removeValue(forKey: session.id)?.retire()
            } else {
                control.observe(session)
            }
        }
        for session in sessions {
            let now = Observed(canvas: session.canvas, connected: session.isConnected)
            guard observed[session.id] != now else { continue }
            observed[session.id] = now
            let waited = isOpening(session.id)
            var action: [String: Any] = ["type": "observe", "connected": now.connected]
            action["canvas"] = session.canvas?.held
            action["started"] = session.kind == .remote ? nil : started
            step(session.id, action)
            if waited, !isOpening(session.id) {
                use(session)
            }
        }
        if observed.keys.contains(where: { !ids.contains($0) }) {
            observed = observed.filter { ids.contains($0.key) }
            views = views.filter { ids.contains($0.key) }
            drawn = drawn.filter { ids.contains($0.key) }
        }
        for (id, feed) in feeds {
            if let state = seen[id], state.browser != nil {
                feed.see(state)
            } else {
                feeds[id] = nil
            }
        }
        for (id, screen) in screens {
            if let state = seen[id], state.screen != nil {
                screen.see(state)
            } else {
                screen.endShare()
                screens[id] = nil
            }
        }
        for id in chats.keys where !ids.contains(id) {
            chats[id] = nil
        }
        for key in stored.keys where !ids.contains(key.session) {
            forget(key)
        }
    }

    /// The runtime's rule for a canvas view (`runtime/src/canvas/view.rs`): a view and an action
    /// in, a step out. Tests run without the runtime and replace it.
    @ObservationIgnored public var viewStep: @MainActor (Data, Data) -> Data? = CanvasStore.runtimeViewStep

    private static func runtimeViewStep(_ view: Data, _ action: Data) -> Data? {
        runtimeAnswer { out, capacity in
            view.withUnsafeBytes { view in
                action.withUnsafeBytes { asked in
                    kodosi_canvas_step(view.bindMemory(to: UInt8.self).baseAddress, UInt(view.count),
                                       asked.bindMemory(to: UInt8.self).baseAddress, UInt(asked.count), out, capacity)
                }
            }
        }
    }

    /// Takes one action on a session's canvas view and keeps what the rule says to draw.
    @discardableResult
    private func step(_ session: String, _ action: [String: Any]) -> [String: Any]? {
        guard let asked = try? JSONSerialization.data(withJSONObject: action),
              let answer = viewStep(views[session] ?? Data(), asked),
              let step = try? JSONSerialization.jsonObject(with: answer) as? [String: Any],
              let next = step["view"], let kept = try? JSONSerialization.data(withJSONObject: next),
              let shown = (step["drawn"] as? [String: Any]).map(Drawn.init)
        else { return nil }
        views[session] = kept
        if drawn[session] != shown {
            drawn[session] = shown
        }
        return step
    }

    public func isNew(_ shown: CanvasShown, in session: String) -> Bool {
        drawn[session]?.new.contains(shown.key) == true
    }

    public func hasNews(_ session: RuntimeSession) -> Bool {
        drawn[session.id]?.new.isEmpty == false
    }

    public func saw(_ shown: CanvasShown, in session: String) {
        step(session, ["type": "saw", "key": shown.key])
    }

    public func current(_ session: RuntimeSession) -> CanvasShown? {
        guard let canvas = session.canvas, !watchingWindow(session) else { return nil }
        return drawn[session.id]?.current.flatMap(canvas.shown)
    }

    public func sections(_ session: RuntimeSession) -> [CanvasSection] {
        drawn[session.id]?.kinds ?? []
    }

    public func showsSomething(_ session: RuntimeSession) -> Bool {
        watchingWindow(session) || !sections(session).isEmpty
    }

    public func watchingWindow(_ session: RuntimeSession) -> Bool {
        session.hasDesktopRun && desktop(session).watching
    }

    public func closedSections(_ session: RuntimeSession) -> [CanvasSection] {
        let open = sections(session)
        return [CanvasSection.files, .browser, .screen].filter { section in
            guard !open.contains(section) else { return false }
            return switch section {
            case .files: session.canvas?.sections.contains(.files) == true
            case .browser: true
            case .screen: session.canvas?.screen != nil || session.showsScreen == true
            }
        }
    }

    public func close(_ section: CanvasSection, in session: RuntimeSession) {
        step(session.id, ["type": "close", "kind": section.rawValue])
    }

    public func open(_ session: RuntimeSession, at section: CanvasSection? = nil) {
        if let section {
            show(section, in: session)
        } else {
            step(session.id, ["type": "open"])
            use(session)
        }
    }

    public func open(_ shown: CanvasShown, in session: RuntimeSession) {
        reveal(shown, in: session)
        use(session)
    }

    public func use(_ session: RuntimeSession) {
        switch current(session) {
        case .browser:
            feed(session.id).open()
        case .screen where session.kind == .remote:
            screenFeed(session.id).open()
        default:
            break
        }
    }

    /// Takes what the host announced since the last time. `open` says the canvas is on screen and
    /// `opens` that this app opens it by itself. `revealed` asks the app to show the canvas;
    /// `arrived` is left for the person to open.
    public func follow(_ session: RuntimeSession, open: Bool, opens: Bool) -> (revealed: Bool, arrived: CanvasShown?) {
        guard let canvas = session.canvas, !watchingWindow(session),
              let step = step(session.id, ["type": "follow", "open": open, "opens": opens])
        else { return (false, nil) }
        return (step["revealed"] as? Bool == true, (step["arrived"] as? String).flatMap(canvas.shown))
    }

    public func reveal(_ shown: CanvasShown, in session: RuntimeSession) {
        stopWatching(session.id)
        step(session.id, ["type": "reveal", "key": shown.key])
    }

    public func closeCanvas(_ session: String) {
        stopWatching(session)
        step(session, ["type": "shut"])
    }

    public func stopWatching(_ session: String) {
        desktops[session]?.hide()
    }

    public func feed(_ session: String) -> BrowserFeed {
        if let feed = feeds[session] {
            return feed
        }
        let feed = BrowserFeed(store: self, session: session)
        seen[session].map(feed.see)
        feeds[session] = feed
        return feed
    }

    public func screenFeed(_ session: String) -> ScreenFeed {
        if let feed = screens[session] {
            return feed
        }
        let feed = ScreenFeed(store: self, session: session)
        seen[session].map(feed.see)
        screens[session] = feed
        return feed
    }

    public var usingMicrophone: Bool {
        desktops.values.contains(where: \.usingMicrophone)
    }

    public func desktop(_ session: RuntimeSession) -> DesktopControl {
        if let desktop = desktops[session.id], desktop.incarnation == session.incarnationId {
            return desktop
        }
        desktops[session.id]?.retire()
        let desktop = DesktopControl(session: session, store: self, commands: commands)
        desktops[session.id] = desktop
        desktop.observe(session)
        return desktop
    }

    public func pick(_ key: String, in session: String) {
        stopWatching(session)
        step(session, ["type": "pick", "key": key])
    }

    public func show(_ section: CanvasSection, in session: RuntimeSession) {
        stopWatching(session.id)
        step(session.id, ["type": "show", "kind": section.rawValue])
        use(session)
    }

    public func showsShelf(_ session: String) -> Bool {
        drawn[session]?.shelf == true
    }

    public func showShelf(_ shown: Bool, in session: String) {
        step(session, ["type": "shelf", "shown": shown])
    }

    public func stored(_ item: CanvasItem, in session: String) -> Data? {
        stored[Stored(session: session, key: item.key, revision: item.revision)]
    }

    public func read(_ key: String, in session: String) -> Double? {
        reads[Self.place(session, key)]
    }

    private static func place(_ session: String, _ key: String) -> String {
        session + "\u{1F}" + key
    }

    public func content(of item: CanvasItem, in session: String) async throws -> (revision: UInt64, data: Data) {
        try Task.checkCancellation()
        let key = Stored(session: session, key: item.key, revision: item.revision)
        if let data = stored[key] {
            storedOrder.removeAll { $0 == key }
            storedOrder.append(key)
            return (item.revision, data)
        }
        let task: Task<(UInt64, Data), any Error>
        if let current = reading[key], !current.task.isCancelled {
            task = current.task
            reading[key]?.readers += 1
        } else {
            task = Task {
                let (revision, data) = try await read(item, in: session)
                store(Stored(session: session, key: item.key, revision: revision), data)
                return (revision, data)
            }
            reading[key] = Reading(task: task)
        }
        defer {
            if reading[key]?.task == task {
                reading[key] = nil
                reads[Self.place(session, item.key)] = nil
            }
        }
        return try await withTaskCancellationHandler {
            let result = try await task.value
            try Task.checkCancellation()
            return result
        } onCancel: {
            Task { @MainActor in
                guard self.reading[key]?.task == task else { return }
                self.reading[key]?.readers -= 1
                if self.reading[key]?.readers == 0 { task.cancel() }
            }
        }
    }

    public func browserStatus() async throws -> BrowserStatus {
        let event = try await commands.request("browser.status", [:])
        return try BrowserStatus(sources: event.value("sources"), sites: event.value("sites"), engine: event.string("engine"),
                                 getting: try? event.value("getting", as: Int.self),
                                 formPredictions: event.value("formPredictions"), crossSiteCookies: event.value("crossSiteCookies"),
                                 adblock: event.value("adblock"), excludedHosts: event.value("excludedHosts"))
    }

    public func setBrowserPrivacy(formPredictions: Bool, crossSiteCookies: Bool, adblock: Bool, excludedHosts: [String]) async throws {
        _ = try await commands.request("browser.set", ["formPredictions": .bool(formPredictions),
                                                       "crossSiteCookies": .bool(crossSiteCookies),
                                                       "adblock": .bool(adblock),
                                                       "excludedHosts": .array(excludedHosts.map(JSONValue.string))])
    }

    public func getBrowser() async throws {
        _ = try await commands.request("browser.get", [:])
    }

    public enum SignInScope: Sendable {
        case site(String)
        case all
    }

    public func copySignIns(from source: String, scope: SignInScope) async throws -> Int {
        let selection: JSONValue = switch scope {
        case let .site(domain): .object(["site": .string(domain)])
        case .all: .string("all")
        }
        return try await commands.request("browser.copy", ["name": .string(source), "scope": selection]).value("sites")
    }

    public func removeCopiedSignIns() async throws -> Int {
        try await commands.request("browser.forget", [:]).value("sites")
    }

    public func removeBrowsingData() async throws {
        _ = try await commands.request("browser.clear", [:])
    }

    public func isOpening(_ session: String) -> Bool {
        drawn[session]?.opening == true
    }

    public func openBrowser(of session: RuntimeSession) async throws {
        guard session.canvas?.browser == nil else {
            show(.browser, in: session)
            return
        }
        try await open(.browser, of: session) {
            try await self.act(.wake, in: session.id)
        }
    }

    public func openScreen(of session: RuntimeSession) async throws {
        guard session.canvas?.screen == nil else {
            show(.screen, in: session)
            return
        }
        try await open(.screen, of: session) {
            _ = try await self.ask(session.id, .object(["type": .string("showScreen")]))
        }
    }

    private func open(_ section: CanvasSection, of session: RuntimeSession, by asking: () async throws -> Void) async throws {
        stopWatching(session.id)
        step(session.id, ["type": "expect", "kind": section.rawValue])
        do {
            try await asking()
        } catch {
            step(session.id, ["type": "expect"])
            throw error
        }
    }

    func shareScreen() async throws -> ScreenSharing {
        try await commands.shareScreen(true)
    }

    func screenSharing() async throws -> ScreenSharing {
        try await commands.screenSharing()
    }

    public func act(_ act: BrowserAct, in session: String) async throws {
        _ = try await ask(session, .object(["type": .string("act"), "action": act.json]))
    }

    public func attach(_ file: URL, in session: String) async throws {
        guard let key = try await upload(file, to: session) else { return }
        stopWatching(session)
        step(session, ["type": "reveal", "key": key])
    }

    func upload(_ file: URL, to session: String, page: Bool = false) async throws -> String? {
        #if os(iOS)
            let given = try await FileCopy.make(of: file)
            defer { FileCopy.remove([given]) }
        #else
            let given = file
        #endif
        let event = try await commands.request("canvas.attach", [
            "sessionId": .string(session), "path": .string(given.path), "page": .bool(page),
        ])
        return try event.value("answer", as: Answer.self).key
    }

    public func remove(_ keys: [String], in session: String) async throws {
        _ = try await ask(session, .object(["type": .string("remove"), "keys": .array(keys.map(JSONValue.string))]))
    }

    public func removeAll(in session: String) async throws {
        try await remove([], in: session)
    }

    public func trash(_ item: CanvasItem, in session: String) async throws {
        _ = try await ask(session, .object(["type": .string("trash"), "key": .string(item.key)]))
    }

    private func ask(_ session: String, _ request: JSONValue) async throws -> Answer {
        let event = try await commands.request("canvas.request", ["sessionId": .string(session), "request": request])
        return try event.value("answer", as: Answer.self)
    }

    private func read(_ item: CanvasItem, in session: String) async throws -> (UInt64, Data) {
        let place = Self.place(session, item.key)
        var revision = item.revision
        var data = Data()
        var total: UInt64?
        for _ in 0 ..< 4 {
            while total.map({ UInt64(data.count) < $0 }) ?? true {
                let offset = UInt64(data.count)
                let answer = try await ask(session, .object([
                    "type": .string("read"), "key": .string(item.key), "revision": .uint(revision), "offset": .uint(offset),
                ]))
                try Task.checkCancellation()
                if answer.answer == "stale", let newer = answer.revision {
                    revision = newer
                    data = Data()
                    total = nil
                    break
                }
                guard answer.answer == "part", answer.key == item.key, answer.revision == revision,
                      answer.offset == offset, let size = answer.total, total == nil || total == size,
                      let encoded = answer.data, let part = Data(base64Encoded: encoded),
                      offset + UInt64(part.count) <= size, !part.isEmpty || size == offset
                else { throw CanvasError.unreadable }
                data.append(part)
                total = size
                reads[place] = size > 0 ? Double(data.count) / Double(size) : 1
            }
            if let total, UInt64(data.count) == total {
                return (revision, data)
            }
        }
        throw CanvasError.unreadable
    }

    private func store(_ key: Stored, _ data: Data) {
        forget(key)
        stored[key] = data
        storedOrder.append(key)
        var bytes = stored.values.reduce(0) { $0 + $1.count }
        while bytes > Self.mostStoredBytes, storedOrder.count > 1 {
            let oldest = storedOrder.removeFirst()
            bytes -= stored.removeValue(forKey: oldest)?.count ?? 0
        }
    }

    private func forget(_ key: Stored) {
        stored[key] = nil
        storedOrder.removeAll { $0 == key }
    }
}
