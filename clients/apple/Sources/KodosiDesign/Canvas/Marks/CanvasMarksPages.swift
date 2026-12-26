import KodosiBridge
import Observation

/// Which canvases have the marks on their thing open here, and the pages that show them.
@MainActor
@Observable
public final class CanvasMarksPages {
    private struct Open {
        let key: String
        /// The person opened them. Else somebody draws there, and the keyboard stays where it is.
        let asked: Bool
        var page: MarksPage?
    }

    /// By the session of the canvas.
    private var open: [String: Open] = [:]
    /// Out of sight, with a stroke that nobody heard yet. Each thing has one at most.
    @ObservationIgnored private var leaving: [MarksPage] = []

    public init() {}

    isolated deinit { closeAll() }

    public func isOpen(on session: String) -> Bool {
        open[session] != nil
    }

    func isOpen(_ key: String, in session: String) -> Bool {
        open[session]?.key == key
    }

    func open(_ key: String, in session: String, asked: Bool) {
        open[session] = Open(key: key, asked: asked)
    }

    /// The person opens the marks on a thing, or puts them away.
    public func press(_ key: String, in session: String) {
        guard let current = open[session], current.key == key else { return open(key, in: session, asked: true) }
        if let page = current.page { page.dismiss() } else { open[session] = nil }
    }

    /// The page for a thing whose marks are open. One that still waits for its last stroke comes back.
    func enter(_ thing: MarkedThing, make: () -> MarksPage) -> MarksPage {
        let (key, session) = (thing.shown.key, thing.session.id)
        if let page = open[session]?.page { return page }
        let page: MarksPage
        if let index = leaving.firstIndex(where: { $0.thing.shown.key == key && $0.thing.session.id == session }) {
            page = leaving.remove(at: index)
            page.call("show()")
        } else {
            page = make()
        }
        page.asked = open[session]?.asked == true
        open[session]?.page = page
        return page
    }

    /// The thing went out of sight, and its marks with it. The person did not put them away.
    func leave(_ key: String, in session: String) {
        guard let current = open[session], current.key == key else { return }
        open[session] = nil
        if let page = current.page {
            hold(page)
            page.dismiss()
        }
    }

    /// The page says that the person is done with it.
    func closed(_ page: MarksPage, _ end: MarksPage.End) {
        if end.waits { hold(page) } else { leaving.removeAll { $0 === page } }
        let (key, session) = (page.thing.shown.key, page.thing.session.id)
        guard open[session]?.page === page else {
            if !end.waits { page.close() }
            return
        }
        page.thing.store.putAwayMarks(on: key, in: session, drawn: end.drawn)
        Task {
            // It lies over the thing until that is as it was.
            await page.rest(at: end.line)
            guard open[session]?.page === page else { return }
            open[session] = nil
            if !leaving.contains(where: { $0 === page }) { page.close() }
        }
    }

    public func keep(_ sessions: Set<String>) {
        close { !sessions.contains($0.thing.session.id) }
        open = open.filter { sessions.contains($0.key) }
    }

    public func closeAll() {
        close { _ in true }
        open = [:]
    }

    private func hold(_ page: MarksPage) {
        if !leaving.contains(where: { $0 === page }) { leaving.append(page) }
    }

    private func close(where goes: (MarksPage) -> Bool) {
        (leaving + open.values.compactMap(\.page)).filter(goes).forEach { $0.close() }
        leaving.removeAll(where: goes)
    }
}
