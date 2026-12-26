import KodosiBridge
import SwiftUI

/// Something on a canvas that people can draw on.
@MainActor
struct MarkedThing {
    let session: RuntimeSession
    let shown: CanvasShown
    let store: CanvasStore
    let pages: CanvasMarksPages
    /// Runs once a question about the marks has gone out.
    let sent: () -> Void
}

/// The page on which people mark a thing of a canvas.
@MainActor
@Observable
final class MarksPage: HostedPage {
    /// How the person left it.
    struct End {
        /// The page under it goes on at this line, or where it was.
        var line: Double?
        /// Marks are left on the thing.
        var drawn = false
        /// A stroke is on this device alone. Once that is heard, the page says all of this again.
        var waits = false
    }

    let thing: MarkedThing
    /// The person opened it, so it gets the keyboard.
    var asked = false
    /// Where the thing begins in its view.
    @ObservationIgnored var left: CGFloat = 0
    /// What the person wrote here and did not send.
    @ObservationIgnored let words: UnsentWords
    @ObservationIgnored private let camera: any MarksCamera
    @ObservationIgnored private let link: PipeLink

    init(_ thing: MarkedThing, camera: any MarksCamera, look: [String: String], scale: Double) {
        self.thing = thing
        self.camera = camera
        let (key, session) = (thing.shown.key, thing.session.id)
        words = thing.store.unsentWords(about: key, in: session)
        link = thing.store.marks(on: key, in: session)
        super.init(.marks, look: look, scale: scale)
        link.onFrame = { [weak self] in self?.call("deliver(frame)", ["frame": String(decoding: $0, as: UTF8.self)]) }
        link.onNews = { [weak self] news in
            if news == .open { self?.call("attach()") }
        }
    }

    override var options: (script: String, values: [String: any Sendable]) {
        let script = """
        title, agent, marked, asked,
        see: () => ask("see"),
        part: (line) => ask("part", line),
        typed: (words) => tell("typed", words),
        ask: (question) => ask("ask", JSON.stringify(question)),
        close: (line, drawn, waits) => tell("close", { line, drawn, waits })
        """
        let values: [String: any Sendable] = [
            "title": thing.shown.title, "agent": thing.session.askedName,
            "marked": thing.session.canvas?.marks(on: thing.shown.key) != nil, "asked": asked,
        ]
        return (script, values)
    }

    override func opened() {
        call("show()")
        if !words.text.isEmpty { write() }
        Task { try? await link.open() }
    }

    override func stopped() {
        link.close()
    }

    override func close() {
        super.close()
        link.close()
    }

    override func hear(_ type: String, _ data: Any?) {
        switch type {
        case "frame":
            if let frame = data as? String { link.send(Data(frame.utf8)) }
        case "typed":
            words.text = data as? String ?? ""
        case "close":
            let said = data as? [String: Any]
            thing.pages.closed(self, End(line: said?["line"] as? Double, drawn: said?["drawn"] as? Bool == true,
                                         waits: said?["waits"] as? Bool == true))
        default:
            break
        }
    }

    override func answer(_ question: String, _ data: Any?) async throws -> Any? {
        switch question {
        case "see":
            do {
                let (place, still) = try await camera.see(from: left)
                return ["place": place.fields, "picture": still.fields]
            } catch {
                thing.store.commands.report(error)
                return nil
            }
        case "part":
            guard let line = data as? Double else { return nil }
            return await camera.part(line)?.fields
        case "ask":
            guard let asked = data as? String else { return false }
            let question = try JSONDecoder().decode(MarksQuestion.self, from: Data(asked.utf8))
            guard await thing.store.ask(question, about: thing.shown, in: thing.session) else { return false }
            thing.sent()
            return true
        default:
            return nil
        }
    }

    /// Shows the words that came back.
    func write() {
        call("write(words)", ["words": words.text])
    }

    /// Puts it away. It says itself when it is done.
    func dismiss() {
        if isHosted {
            call("dismiss()")
        } else {
            thing.pages.closed(self, End())
        }
    }

    /// Gives the thing back as it was.
    func rest(at line: Double?) async {
        await camera.rest(line)
    }
}
