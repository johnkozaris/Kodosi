import Foundation
@testable import KodosiBridge
@testable import KodosiDesign
import KodosiKit
import Testing

@MainActor
@Suite(.timeLimit(.minutes(1)))
final class SessionChatTests {
    private let log = ProjectCommandLog()
    private let commands = CommandSink()
    private let links: PipeLinks
    private let chats: ChatStore
    private let chat: SessionChat
    private var watching: Task<Void, Never>?

    init() {
        UnsentWords.rule = draftRule
        commands.transport = { [log] data in
            RuntimeContract.verify(data)
            log.append(data)
            return 0
        }
        commands.frames = { [log] frame, pipe in
            log.append(frame, to: pipe)
            return 0
        }
        links = PipeLinks(commands: commands)
        chats = ChatStore(commands: commands, links: links)
        chat = chats.chat(UUIDv7.generate())
    }

    isolated deinit {
        watching?.cancel()
    }

    private func open() async throws {
        watching = Task { [chat] in await chat.watch() }
        _ = try await opened(log.next("pipe.open"), on: commands, in: links)
    }

    private func sent() throws -> [String: Any] {
        let data = try #require(log.take("frame")?["data"] as? Data)
        return try #require(JSONSerialization.jsonObject(with: data) as? [String: Any])
    }

    /// Shows a conversation the way the runtime does: its unsent message comes first.
    private func show(_ destination: String, key: String?, draft: [String: Any]? = nil, asking: Bool = false) throws {
        if let key, let draft {
            try chat.receive(JSONSerialization.data(withJSONObject: ["draft": ["key": key, "draft": draft] as [String: Any]]))
        }
        let ask: [String: Any] = ["id": "a", "body": ["kind": "plan", "text": "Review", "choices": ["go"]] as [String: Any]]
        let snapshot: [String: Any] = [
            "destination": destination, "revision": 1, "state": "idle", "facts": ["draftKey": key as Any? ?? NSNull()], "items": [],
            "asks": asking ? [ask] : [],
        ]
        try chat.receive(JSONSerialization.data(withJSONObject: ["snapshot": snapshot]))
    }

    private func conversation(of command: [String: Any]) throws -> String {
        let place = try #require(command["place"] as? [String: Any])
        #expect(place["in"] as? String == "chat")
        return try #require(place["conversation"] as? String)
    }

    private func saved() throws -> (key: String, text: String)? {
        guard let command = log.take("draft.save") else { return nil }
        let draft = try #require(command["draft"] as? [String: Any])
        return try (conversation(of: command), #require(draft["text"] as? String))
    }

    @Test func `words from before the chat was open never replace its unsent message`() throws {
        let first = String(repeating: "ab", count: 32)
        let second = String(repeating: "cd", count: 32)
        chat.write("from Notes")
        #expect(try saved() == nil)
        try show("one", key: first, draft: ["text": "/plan\n  later", "literal": true, "quote": "original"])
        #expect(chat.draft == pieces("/plan\n  later", "from Notes") && chat.quote == "original")
        let joined = try #require(try saved())
        #expect(joined.key == first && joined.text == chat.draft)

        // An answer that nobody waits for any more joins the message too, also when the provider rebuilds the chat.
        try show("one", key: first, asking: true)
        chat.turnToQuestion()
        chat.draft = "Unfinished answer"
        try show("rebuilt", key: first)
        #expect(chat.draft == pieces("/plan\n  later", "from Notes", "Unfinished answer"))
        #expect(try saved()?.key == first)

        // A new conversation without a key starts empty and keeps what is written until its key comes.
        try show("new", key: nil)
        #expect(chat.draft.isEmpty && chat.quote == nil)
        chat.draft = "/compact"
        try show("new", key: second, draft: ["text": ""])
        #expect(chat.draft == "/compact")
        #expect(try saved()?.key == second)

        try show("one", key: first, draft: ["text": "Stored"])
        #expect(chat.draft == "Stored")
        #expect(try saved() == nil && log.take("chat.send") == nil)
    }

    @Test func `an attachment belongs to the original conversation, including a late picker result`() throws {
        let first = String(repeating: "fa", count: 32)
        try show("initial", key: first)
        let selected = chat.attachments
        let photo = ChatDraftPicture(data: Data([1]), thumbnail: nil)
        try #require(selected.add(photo))
        try show("renewed", key: first)
        #expect(chat.attachments.pictures == [photo])
        try show("other", key: String(repeating: "ba", count: 32))
        #expect(!selected.add(photo))
        #expect(chat.attachments.isEmpty && !chat.sendable)
        #expect(log.take("chat.send") == nil)
    }

    @Test func `late dictation follows the original draft but never sends to a replacement destination`() throws {
        let first = String(repeating: "ab", count: 32)
        let second = String(repeating: "cd", count: 32)
        try show("one", key: first, draft: ["text": "Write"])
        let target = try #require(chat.replyTarget)
        try show("reconnected", key: first)
        chat.keepDictation("more", for: target)
        #expect(chat.draft == pieces("Write", "more"))

        let resumed = try #require(chat.replyTarget)
        try show("two", key: second)
        chat.draft = "Different conversation"
        chat.keepDictation("Last words", for: resumed)
        let append = try #require(log.take("draft.append"))
        #expect(try conversation(of: append) == first)
        #expect(append["text"] as? String == "Last words")
        #expect(chat.draft == "Different conversation")
        chats.keep([])
        chat.keepDictation("After sign-out", for: resumed)
        #expect(log.take("draft.append") == nil)
        #expect(log.take("chat.send") == nil)
    }

    @Test func `reset cannot redirect an in-flight send`() async throws {
        try await open()
        let first = "01927cb7-97ae-727d-a720-751ee686bbc3"
        let second = "01927cb7-97ae-727d-a720-751ee686bbc4"
        chat.receive(Data("""
        {"snapshot":{"destination":"\(first)","revision":1,"state":"idle","facts":{},"items":[]}}
        """.utf8))
        chat.write("/review Read the first file")
        try #require(chat.submit())
        chat.receive(Data("""
        {"update":{"revision":2,"changes":[{"change":"reset","destination":"\(second)"}]}}
        """.utf8))
        let sent = try await log.next("chat.send")
        #expect(sent["destination"] as? String == first && sent["conversation"] == nil)
        #expect((sent["draft"] as? [String: Any])?["literal"] as? Bool == true)
        let refusal = try pipeEvent("command.error", [
            "requestId": #require(sent["requestId"]), "operation": "chat.send", "message": "Conversation changed", "cause": "notSent",
        ])
        commands.receive(refusal)
        try await waitForUpdate { !self.chat.sending }
        #expect(chat.draft == "/review Read the first file")
        try #require(chat.submit())
        let retry = try await log.next("chat.send")
        #expect(retry["destination"] as? String == second)
        chat.draft += "  indented"
        watching?.cancel()
        await watching?.value
        #expect(log.take("pipe.close") == nil)
        let accepted = try pipeEvent("command.done", ["requestId": #require(retry["requestId"]), "operation": "chat.send"])
        commands.receive(accepted)
        _ = try await log.next("pipe.close")
        #expect(!chat.sending && chat.draft.trimmingCharacters(in: .whitespaces) == "indented")
    }

    @Test(arguments: [false, true])
    func `a late receipt never consumes the replacement editor or revives an accepted draft`(edit: Bool) async throws {
        try await open()
        let key = String(repeating: "ab", count: 32)
        try show(UUIDv7.generate(), key: key)
        chat.draft = "plan"
        try #require(chat.submit())
        let sent = try await log.next("chat.send")
        try show(UUIDv7.generate(), key: String(repeating: "cd", count: 32), draft: ["text": "Other"])
        #expect(chat.draft == "Other")
        try show(UUIDv7.generate(), key: key, draft: ["text": "plan"])
        #expect(chat.draft == "plan")
        if edit { chat.draft = "planet" }
        while log.take("draft.save") != nil {}
        #expect(sent["conversation"] as? String == key)
        let accepted = try pipeEvent("command.done", ["requestId": #require(sent["requestId"]), "operation": "chat.send"])
        commands.receive(accepted)
        try await waitForUpdate { !self.chat.sending }
        // What was written behind the sent words since then stays.
        #expect(chat.draft == (edit ? "et" : ""))
        let left = try #require(try saved())
        #expect(left.key == key && left.text == chat.draft)
    }

    @Test func `answers go only to the current question and never consume the draft`() async throws {
        try await open()
        chat.receive(Data(#"""
        {"snapshot":{"destination":"same","revision":1,"state":"working","facts":{},"items":[],
            "commands":[{"name":"model","opens":"model"}]}}
        """#.utf8))
        #expect(chat.control(of: "/model") == .model)
        chat.write("/review later")
        chat.quote = "Original"
        let picture = ChatDraftPicture(data: Data([1]), thumbnail: nil)
        try #require(chat.attachments.add(picture))
        chat.receive(Data(#"""
        {"update":{"revision":2,"changes":[{"change":"asks","asks":[
            {"id":"first","body":{"kind":"plan","text":"Read","choices":["go"]}},
            {"id":"second","body":{"kind":"plan","text":"Write","choices":["go"]}}
        ]}]}}
        """#.utf8))
        chat.turnToQuestion()
        #expect(chat.draft.isEmpty && !chat.sendable && !chat.submit())
        #expect(log.take("frame") == nil)
        let first = try #require(chat.question)
        #expect(!chat.answer(ChatAsk(id: "second", body: .plan("Write", choices: [.go])), .plan(.go)))
        #expect(chat.answer(first, .deny(nil)))
        #expect(try sent()["ask"] as? String == "first")
        #expect(!chat.answer(first, .plan(.go)))
        chat.turnToQuestion()
        chat.draft = "/model"
        #expect(chat.control(of: chat.draft) == nil)
        #expect(chat.submit())
        let command = try sent()
        #expect(command["ask"] as? String == "second")
        #expect((command["answer"] as? [String: String]) == ["kind": "deny", "text": "/model"])
        #expect(chat.question == nil && chat.canWriteMessage)
        #expect(chat.draft == "/review later" && chat.literalDraft)
        #expect(chat.quote == "Original" && chat.attachments.pictures == [picture])
    }

    @Test func `a question leaves the box to the message that the person writes`() async throws {
        try await open()
        try show("one", key: nil)
        chat.draft = "Also add the"
        try show("one", key: nil, asking: true)
        #expect(chat.question?.id == "a" && chat.answering == nil)
        chat.draft += " dark colours"
        #expect(chat.submit())
        let message = try await log.next("chat.send")
        #expect((message["draft"] as? [String: Any])?["text"] as? String == "Also add the dark colours")
        #expect(log.take("frame") == nil)
        try commands.receive(pipeEvent("command.done", ["requestId": #require(message["requestId"]), "operation": "chat.send"]))
        try await waitForUpdate { !self.chat.sending }
        #expect(chat.answering?.id == "a" && chat.draft.isEmpty)

        chat.write("Later")
        #expect(chat.answering == nil)
        chat.turnToQuestion()
        chat.draft = "Only read"
        #expect(chat.submit())
        #expect(try sent()["answer"] as? [String: String] == ["kind": "deny", "text": "Only read"])
        #expect(chat.draft == "Later")

        try show("one", key: nil)
        chat.draft = ""
        chat.writing = true
        try show("one", key: nil, asking: true)
        #expect(chat.answering == nil)
        chat.writing = false
        #expect(chat.answering?.id == "a")
    }

    @Test func `a question in the terminal closes the box only when no message is in it`() throws {
        try show("one", key: nil)
        chat.receive(Data(#"{"update":{"revision":2,"changes":[{"change":"asks","asks":[{"id":"native","body":{"kind":"terminal"}}]}]}}"#.utf8))
        #expect(!chat.canCompose && !chat.canTurnToQuestion)
        chat.write("Later")
        #expect(chat.canCompose && !chat.canTurnToQuestion && chat.draft == "Later")
    }

    @Test func `form answers belong to the original question`() async throws {
        try await open()
        func show(_ destination: String = "one", title: String = "Where?") {
            chat.receive(Data("""
            {"snapshot":{"destination":"\(destination)","revision":1,"state":"asking","facts":{},"items":[],"asks":[
                {"id":"form","body":{"kind":"question","questions":[
                    {"question":"\(title)","options":[]},{"question":"Route","options":[{"label":"Rail"}]}
                ]}}
            ]}}
            """.utf8))
        }
        show()
        let first = try #require(chat.question)
        let picks: [[ChatPick]] = [[.words("Zürich 🚃")], [.option(0)]]
        chat.pick(picks[0], at: 0, for: first)
        chat.pick(picks[1], at: 1, for: first)
        chat.releaseIdleHistory()
        show()
        #expect(chat.picks(for: first) == [0: picks[0], 1: picks[1]])
        chat.answer(first, .answers(picks))
        #expect(try sent()["answer"] as? NSDictionary == ["kind": "answers", "answers": [["Zürich 🚃"], [0]]])
        show(title: "When?")
        let next = try #require(chat.question)
        chat.pick([.words("stale")], at: 0, for: first)
        #expect(chat.picks(for: next).isEmpty)
        chat.pick([.words("Tomorrow")], at: 0, for: next)
        show("two", title: "When?")
        #expect(chat.picks(for: next).isEmpty)
    }

    @Test func `unconfirmed answers recover in order within one conversation`() async throws {
        try await open()
        func show(_ destination: String = "one", first: String = "Read") {
            chat.receive(Data("""
            {"snapshot":{"destination":"\(destination)","revision":1,"state":"asking","facts":{},"items":[],"asks":[
                {"id":"first","body":{"kind":"plan","text":"\(first)","choices":["go"]}},
                {"id":"second","body":{"kind":"plan","text":"Write","choices":["go"]}}
            ]}}
            """.utf8))
        }
        func reply(_ text: String) {
            chat.draft = text
            #expect(chat.submit())
            #expect(log.take("frame") != nil)
        }
        show()
        reply("Wait")
        reply("Do not write")
        show()
        #expect(chat.draft == "Wait" && chat.unconfirmedAnswer?.id == "first")
        #expect(log.take("frame") == nil)
        reply("Wait")
        #expect(chat.draft == "Do not write" && chat.unconfirmedAnswer?.id == "second")
        reply("Do not write")
        chat.draft = "My newer draft"
        show()
        #expect(chat.draft == "Wait" && chat.unconfirmedAnswer?.id == "first")
        let closed = Data(#"{"update":{"revision":2,"changes":[{"change":"asks","asks":[]}]}}"#.utf8)
        chat.receive(closed)
        #expect(chat.draft == "My newer draft")
        chat.draft = ""
        show()
        let oldPlan = try #require(chat.question)
        reply("For the old plan")
        show(first: "Publish")
        #expect(chat.draft.isEmpty && chat.unconfirmedAnswer == nil)
        #expect(!chat.answer(oldPlan, .plan(.go)))
        #expect(log.take("frame") == nil)
        reply("For this conversation")
        show("two", first: "Publish")
        #expect(chat.draft.isEmpty && chat.unconfirmedAnswer == nil)
        for edit in ["", "For review", "My changes"] {
            show()
            reply("For review")
            show()
            #expect(chat.draft == "For review")
            if !edit.isEmpty {
                chat.draft = "Revision"
                chat.draft = edit
            }
            chat.receive(closed)
            #expect(chat.unconfirmedAnswer == nil)
            #expect(chat.draft == (edit == "For review" ? "" : edit))
            #expect(log.take("frame") == nil)
        }
        chat.draft = ""
        show()
        reply("Check")
        reply("Keep")
        chat.receive(Data(#"{"answerRejected":"first"}"#.utf8))
        #expect(chat.draft == "Check" && chat.unconfirmedAnswer?.id == "first")
        chat.draft = "Edit"
        chat.receive(Data(#"{"answerRejected":"first"}"#.utf8))
        #expect(chat.draft == "Edit")
        #expect(log.take("frame") == nil)
        reply("Edit")
        #expect(chat.question == nil)
    }

    @Test func `words under a question become the message when they were not sent`() async throws {
        try await open()
        func show(asking: Bool) {
            let ask = asking ? #"{"id":"a","body":{"kind":"plan","text":"Review","choices":["go"]}}"# : ""
            chat.receive(Data("""
            {"snapshot":{"destination":"one","revision":1,"state":"asking","facts":{},"items":[],"asks":[\(ask)]}}
            """.utf8))
        }
        show(asking: true)
        chat.draft = "Use the staging database"
        #expect(try chat.answer(#require(chat.question), .plan(.go)))
        show(asking: false)
        #expect(chat.draft == "Use the staging database")

        show(asking: true)
        chat.turnToQuestion()
        chat.draft = "Run the linter first"
        show(asking: false)
        #expect(chat.draft == pieces("Use the staging database", "Run the linter first"))

        chat.draft = ""
        show(asking: true)
        chat.draft = "Never sent"
        let frames = commands.frames
        commands.frames = { _, _ in Int32(KODOSI_FFI_BUSY) }
        #expect(!chat.submit())
        commands.frames = frames
        show(asking: false)
        #expect(chat.draft == "Never sent")
    }

    @Test func `a field that writes late mixes neither the message with an answer nor an answer with the message`() async throws {
        try await open()
        func show(asking: Bool) {
            let ask = asking ? #"{"id":"a","body":{"kind":"plan","text":"Review","choices":["go"]}}"# : ""
            chat.receive(Data("""
            {"snapshot":{"destination":"one","revision":1,"state":"asking","facts":{},"items":[],"asks":[\(ask)]}}
            """.utf8))
        }
        show(asking: false)
        chat.draft = "Look at the foot"
        show(asking: true)
        chat.turnToQuestion()
        chat[wordsFor: nil] = "Look at the footer"
        #expect(chat.draft.isEmpty && !chat.submit())
        let question = try #require(chat.question)
        chat.draft = "Not now"
        #expect(chat.submit())
        show(asking: false)
        chat[wordsFor: question] = "Not now, later"
        #expect(chat.draft == "Look at the footer")
    }

    @Test func `stale text actions cannot change another draft`() throws {
        func show(_ destination: String, asks: String = "[]") {
            chat.receive(Data("""
            {"snapshot":{"destination":"\(destination)","revision":1,"state":"idle","facts":{},"items":[],"asks":\(asks)}}
            """.utf8))
        }
        show("one")
        let menu = try #require(chat.messageDraft)
        menu.write("First")
        #expect(chat.draft == "First")
        chat.draft = ""
        show("one", asks: #"[{"id":"question","body":{"kind":"plan","text":"Read","choices":["go"]}}]"#)
        #expect(chat.messageDraft == nil)
        menu.write("Late")
        menu.quote("Later")
        #expect(chat.draft.isEmpty && chat.quote == nil)
        show("two")
        menu.write("First")
        menu.quote("First")
        #expect(chat.draft.isEmpty && chat.quote == nil)
        chat.messageDraft?.quote("Second")
        #expect(chat.quote == "Second")
    }

    @Test func `refused answers retain the draft without automatic retry`() async throws {
        try await open()
        let snapshot = Data("""
        {"snapshot":{"destination":"01927cb7-97ae-727d-a720-751ee686bbc3","revision":1,"state":"asking","facts":{},"items":[],
        "asks":[{"id":"question","body":{"kind":"question","questions":[]}}]}}
        """.utf8)
        chat.receive(snapshot)
        chat.draft = "Wait for me"
        let frames = commands.frames
        commands.frames = { [log] frame, pipe in
            log.append(frame, to: pipe)
            return Int32(KODOSI_FFI_BUSY)
        }
        #expect(!chat.submit())
        #expect(chat.draft == "Wait for me" && chat.question?.id == "question")
        #expect(chat.unconfirmedAnswer == chat.question)
        #expect(chat.pendingAnswers == 0 && !chat.canWrite)
        #expect(log.take("frame") != nil)
        commands.frames = frames
        let pipe = try await opened(log.next("pipe.open"), on: commands, in: links)
        #expect(!chat.submit())
        chat.receive(snapshot)
        #expect(log.take("frame") == nil)
        #expect(chat.submit())
        #expect(chat.question == nil && chat.draft.isEmpty && chat.unconfirmedAnswer == nil)
        #expect(log.take("frame") != nil)
        #expect(log.take("frame") == nil)

        try links.receive(pipeEvent("pipe.lost", ["pipe": pipe]))
        try links.receive(pipeEvent("pipe.opened", ["pipe": pipe]))
        chat.receive(snapshot)
        #expect(chat.unconfirmedAnswer == chat.question)
        #expect(chat.draft == "Wait for me" && chat.question?.id == "question")
        #expect(log.take("frame") == nil)
    }

    @Test func `chat controls carry the visible conversation and most recent revision`() async throws {
        try await open()
        let destination = "01927cb7-97ae-727d-a720-751ee686bbc3"
        chat.receive(Data("""
        {"snapshot":{"destination":"\(destination)","revision":7,"state":"working","facts":{},
            "items":[{"id":"a","at":1,"body":{"kind":"text","text":"Hi","live":true}}],
            "peers":[{"terminal":"other","name":"Review","agent":"codex"}],
            "settings":[{"key":"mode","kind":"choice","label":"Mode","value":"ask","options":["ask","auto"]}]}}
        """.utf8))
        chat.receive(Data(#"{"update":{"revision":8,"changes":[{"change":"text","id":"a","text":"!"}]}}"#.utf8))
        func check(_ name: String) throws {
            let fields = try sent()
            #expect(fields["do"] as? String == name)
            #expect(fields["destination"] as? String == destination)
            if name == "stop" {
                #expect(fields["revision"] as? Int == 8)
            }
        }
        chat.stop()
        try check("stop")
        let peer = try #require(chat.peers.first)
        #expect(chat.handOff(peer))
        try check("handOff")
        chat.askSettings()
        try check("settings")
        let setting = try #require(chat.settings.first)
        chat.set(setting, to: "auto")
        try check("set")
        chat.set(setting, to: "ask")
        #expect(log.take("frame") == nil)
        #expect(chat.settings.first?.value == "auto")
    }

    @Test func `a failed settings change cannot reopen chat across accounts`() async throws {
        try await open()
        chat.receive(Data("""
        {"snapshot":{"destination":"01927cb7-97ae-727d-a720-751ee686bbc3","revision":1,"state":"asking","facts":{},"items":[],
        "settings":[{"key":"mode","kind":"choice","label":"Mode","value":"ask","options":["ask","auto"]}]}}
        """.utf8))
        let setting = try #require(chat.settings.first)
        let (transport, frames) = (commands.transport, commands.frames)
        commands.transport = nil
        commands.frames = nil
        chat.set(setting, to: "auto")
        #expect(chat.settings.first?.value == "ask")
        commands.setAccount(userId: "another", epoch: 1)
        commands.transport = transport
        commands.frames = frames
        try await waitForUpdate { self.chat.failure != nil }
        #expect(chat.canReopen && !chat.linked)
        #expect(log.take("pipe.open") == nil)
        #expect(log.take("frame") == nil)
    }
}
