import AppKit
import KodosiBridge
import KodosiDesign

extension AppDependencies {
    func startShortcuts() {
        guard shortcutMonitor == nil else { return }
        shortcutMonitor = NSEvent.addLocalMonitorForEvents(matching: [.keyDown, .leftMouseDown, .rightMouseDown]) { [weak self] event in
            self?.takes(event) == true ? nil : event
        }
    }

    /// True when the event goes no further: it is a shortcut, or it waits for the session that the person picked.
    func takes(_ event: NSEvent) -> Bool {
        guard event.type == .keyDown else {
            typeAhead.interrupt()
            return false
        }
        workbench.keepShown()
        return handleKey(event) || waits(event)
    }

    private func handleKey(_ event: NSEvent) -> Bool {
        if let recorder = shortcutRecorder {
            return recorder(event)
        }
        if event.keyCode == 53, event.modifierFlags.intersection(.deviceIndependentFlagsMask).isEmpty, leavesPage(in: event.window) {
            workbench.leavePage()
            return true
        }
        guard let chord = KeyChord(event: event), chord.canBeShortcut, let (action, number) = settings.shortcuts.match(chord),
              let window = event.window, let place = AppWindow(window)
        else { return false }
        let inNotes = place == .notes
        guard chord.key != "↩" || !(inNotes || window.firstResponder is NSText) else { return false }
        typeAhead.interrupt()
        guard canPerform(action) else {
            return action.actsOnStage && (inNotes || workbench.keyboard.stageTakesKeys && (workbench.section != .sessions || showsDosiCanvas))
        }
        if action.picksSession {
            perform(action, number: number)
        } else {
            DispatchQueue.main.async { self.perform(action, number: number) }
        }
        return true
    }

    /// Escape leaves Settings and Friends where nothing else takes it: no sheet, palette or popover is open, and
    /// no field is being written in.
    private func leavesPage(in window: NSWindow?) -> Bool {
        guard let window, AppWindow(window) == .main, workbench.section == .settings || workbench.section == .people else { return false }
        return workbench.keyboard.stageTakesKeys && !window.hasKodosiOverlay && !(window.firstResponder is NSText)
    }

    func canPerform(_ action: AppShortcut) -> Bool {
        // A sheet in front keeps the window. Only the launcher gives way, and its words wait in its draft.
        guard accountKnown, !action.opensOver || [nil, .opened(.launcher)].contains(sheet) else { return false }
        if notesFront {
            return switch action {
            case .notes, .close, .newTerminal, .sameAgent, .quickTerminal, .resume, .goTo, .settings: true
            default: false
            }
        }
        let shown = workbench.keyboard.stageTakesKeys && workbench.section == .sessions && !showsDosiCanvas
        let selected = shown && workbench.selectedSessionId != nil
        let staged = shown && !workbench.stagedSessionIds.isEmpty
        return switch action {
        case .details, .zoom, .minimize: selected
        case .share: sessionInFront != nil
        case .findInChat: findTarget != nil
        case .recordMeeting: meetingInFront != nil && !listener.busy && !listener.recordingOnHost
        case .face: sessionInFront?.canSwitchFace == true
        case .canvas, .canvasFiles: canvasInFront != nil
        case .canvasBrowser: canvasInFront?.session.canControl == true
        case .previousTerminal, .nextTerminal, .numberedTerminal: staged
        case .leftTerminal, .rightTerminal, .upTerminal, .downTerminal: selected
        case .layout: shown
        case .close: workbench.keyboard.stageTakesKeys
        case .newProject: account.isReady
        case .dosi: workbench.dosiOn
        case .stopDosi: dosi.busy && workbench.dosiOpen
        case .notes: notes.notebook != nil
        default: true
        }
    }

    func perform(_ action: AppShortcut, number: Int? = nil) {
        if notesFront, action != .notes, action != .close {
            showWindow()
        }
        switch action {
        case .newTerminal: openLauncher()
        case .sameAgent: openQuickTerminal(like: selectedAgentTerminal)
        case .quickTerminal: openQuickTerminal()
        case .resume: workbench.overlay = .history
        case .close where notesFront: closeNotesWindow()
        case .close where showsDosiCanvas: workbench.dosiCanvasShown = false
        case .close: closeSelected()
        case .goTo: workbench.overlay = workbench.overlay == .palette ? nil : .palette
        case .newProject: workbench.overlay = .newProject
        case .machines: workbench.showMachines()
        case .friends: workbench.togglePage(.people)
        case .sidebar: workbench.sidebarCollapsed.toggle()
        case .dosi: toggleDosi()
        case .stopDosi: dosi.stop()
        case .notes: toggleNotes()
        case .settings: workbench.togglePage(.settings)
        case .fullScreen: AppWindow.main.window?.toggleFullScreen(nil)
        case .minimize, .zoom, .details: performOnSelected(action)
        case .share: share()
        case .findInChat: workbench.request = findTarget.map { .find($0) }
        case .recordMeeting: workbench.overlay = meetingInFront.map(WorkbenchState.Overlay.meeting)
        case .face: switchFace()
        case .canvas: showCanvas(at: nil)
        case .canvasFiles: showCanvas(at: .files)
        case .canvasBrowser: showCanvas(at: .browser)
        case .layout: workbench.setStageLayout(workbench.stageLayout == .single ? .grid : .single)
        default: move(action, number: number)
        }
    }

    func openNotes() {
        if notes.notebook != nil {
            showNotesWindow()
        }
    }

    private func toggleNotes() {
        if notesFront {
            closeNotesWindow()
        } else {
            openNotes()
        }
    }

    private func performOnSelected(_ action: AppShortcut) {
        guard let selected = workbench.selectedSessionId else { return }
        switch action {
        case .minimize: dismissSession(selected)
        case .zoom: workbench.toggleFocus(selected)
        default: workbench.overlay = .details(selected)
        }
    }

    /// The session a command acts on: the one in front, unless a sheet or Dosi's canvas covers it.
    private var sessionInFront: RuntimeSession? {
        workbench.keyboard.stageTakesKeys && !showsDosiCanvas ? frontSessionId.flatMap(session) : nil
    }

    /// What a meeting recorded from the menu bar is for: the agent of the session in front, on this Mac.
    private var meetingInFront: MeetingTarget? {
        sessionInFront.flatMap(MeetingTarget.init)
    }

    /// Dosi takes Find while the keyboard is in its panel or no session is in front. Otherwise the chat of that session does.
    private var findTarget: WorkbenchState.FindTarget? {
        let session = sessionInFront
        if workbench.dosiOpen, !workbench.sidebarCollapsed, !dosi.items.isEmpty, workbench.keyboard.writing == .dosi || session == nil {
            return .dosi
        }
        guard let session, workbench.showsChat(session), !session.showsChatProgress else { return nil }
        return .session(session.id)
    }

    private var canvasInFront: (session: RuntimeSession, place: CanvasPlace)? {
        guard let session = sessionInFront else { return nil }
        if workbench.section == .projects, let project = workbench.selectedProjectId {
            return (session, canvasPlace(in: projectWorkspace(project), showing: session))
        }
        return (session, stageCanvasPlace)
    }

    private func switchFace() {
        guard let session = sessionInFront, session.canSwitchFace else { return }
        sessions.pick(session.shownFace == .chat ? .terminal : .chat, of: session.id)
    }

    /// Opens the canvas of the session in front at a kind, or opens and hides it when no kind is named.
    private func showCanvas(at section: CanvasSection?) {
        guard let (session, place) = canvasInFront else { return }
        if section == nil, place.open == session.id {
            place.hide()
            return
        }
        if section == .browser {
            openBrowser(of: session)
        }
        place.show(session, section)
    }

    private func share() {
        guard let session = sessionInFront else { return }
        workbench.overlay = session.isOwner ? .share(session.id) : .details(session.id)
    }

    private func move(_ action: AppShortcut, number: Int?) {
        switch action {
        case .previousTerminal: workbench.selectAdjacentSession(offset: -1)
        case .nextTerminal: workbench.selectAdjacentSession(offset: 1)
        case .leftTerminal: selectSession(.left)
        case .rightTerminal: selectSession(.right)
        case .upTerminal: selectSession(.up)
        case .downTerminal: selectSession(.down)
        default: selectSession(number: number ?? 1)
        }
    }

    private func closeSelected() {
        let main = AppWindow.main.window
        let window = NSApp.keyWindow ?? main
        if window === main, workbench.section == .sessions, let selected = workbench.selectedSessionId,
           workbench.stagedSessionIds.contains(selected)
        {
            workbench.request = .close(selected)
        } else {
            window?.performClose(nil)
        }
    }

    private func selectSession(number: Int) {
        let staged = workbench.stagedSessionIds
        guard !staged.isEmpty else { return }
        workbench.showSession(number == 9 ? staged[staged.count - 1] : staged[min(number, staged.count) - 1])
    }

    private func selectSession(_ direction: SessionTilesLayout.Direction) {
        guard workbench.focusedSessionId == nil, let room = workbench.tileRoom,
              let selected = workbench.selectedSessionId,
              let index = workbench.stagedSessionIds.firstIndex(of: selected),
              let next = SessionTilesLayout.neighbor(
                  of: index, count: workbench.stagedSessionIds.count, in: CGRect(origin: .zero, size: room), direction,
              )
        else { return }
        workbench.selectSession(workbench.stagedSessionIds[next])
    }
}
