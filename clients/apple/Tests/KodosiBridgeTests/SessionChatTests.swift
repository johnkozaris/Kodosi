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
    private let links: DocumentLinks
    private let chats: ChatStore
    private let chat: SessionChat
    private var watching: Task<Void, Never>?

    init() {
        commands.transport = { [log] data in
            RuntimeContract.verify(data)
            log.append(data)
            return 0
        }
        links = DocumentLinks(commands: commands)
        chats = ChatStore(commands: commands, links: links)
        chat = chats.chat(UUIDv7.generate())
    }

    isolated deinit {
        watching?.cancel()
    }

    private func open() async throws {
        watching = Task { [chat] in await chat.watch() }
        _ = try await opened(log.next("document.open"), on: commands, in: links)
    }

    private func sent() throws -> [String: Any] {
        let message = try #require(log.take("document.send")?["data"] as? String)
        let data = try #require(Data(base64Encoded: message))
        return try #require(JSONSerialization.jsonObject(with: data) as? [String: Any])
    }

    @Test func `a closing question cannot overwrite a saved message that is still loading`() throws {
        func show(asking: Bool, key: String? = "ab") {
            let ask = asking ? #"{"id":"a","body":{"kind":"plan","text":"Review","choices":["go"]}}"# : ""
            let facts = key.map { #""draftKey":"\#(String(repeating: $0, count: 32))""# } ?? ""
            chat.receive(Data("""
            {"snapshot":{"destination":"same","revision":1,"state":"idle","facts":{\(facts)},"items":[],"asks":[\(ask)]}}
            """.utf8))
        }
        func restore(_ text: String?) throws {
            let read = try #require(log.take("chat.draft"))
            var fields: [String: Any] = try ["requestId": #require(read["requestId"]), "operation": "chat.draft"]
            if let text { fields["draft"] = ["text": text, "literal": true, "quote": "original"] as [String: Any] }
            #expect(try commands.receive(documentEvent("chat.result", fields)) == .caller)
        }
        show(asking: true, key: nil)
        chat.draft = "Unfinished answer"
        chat.receive(Data("""
        {"update":{"revision":2,"changes":[{"change":"asks","asks":[]},{"change":"facts","facts":{"draftKey":"\(String(repeating: "ab", count: 32))"}}]}}
        """.utf8))
        #expect(log.take("chat.saveDraft") == nil)
        try restore("/plan\n  later")
        show(asking: true)
        #expect(chat.draft.isEmpty && !chat.unsent)
        chat.write("from Notes")
        #expect(chat.draft.isEmpty)
        show(asking: false)
        #expect(chat.draft == "/plan\n  later Unfinished answer from Notes" && chat.literalDraft && chat.quote == "original")
        show(asking: true, key: "cd")
        chat.draft = "Keep these words"
        show(asking: false, key: "cd")
        try restore(nil)
        #expect(chat.draft == "Keep these words")
        show(asking: false, key: "ef")
        chat.draft = "Newer"
        try restore("Older")
        #expect(chat.draft == "Newer" && !chat.literalDraft && chat.quote == nil)
        show(asking: true, key: "ad")
        chat.draft = "/check first"
        show(asking: false, key: "ad")
        let read = try #require(log.take("chat.draft"))
        let failed = try documentEvent("chat.error", ["requestId": #require(read["requestId"]), "operation": "chat.draft", "message": "Unavailable"])
        #expect(commands.receive(failed) == .caller)
        #expect(chat.draft == "/check first" && chat.literalDraft)
        show(asking: true, key: "ad")
        chat.draft = "before proceeding"
        show(asking: false, key: "ad")
        #expect(chat.draft == "/check first before proceeding")
        while let saved = log.take("chat.saveDraft") {
            #expect(saved["key"] as? String != String(repeating: "ad", count: 32))
        }

        show(asking: false, key: "fa")
        let missing = try #require(log.take("chat.draft"))
        let unavailable = try documentEvent("chat.error", ["requestId": #require(missing["requestId"]), "operation": "chat.draft", "message": "Unavailable"])
        #expect(commands.receive(unavailable) == .caller)
        show(asking: false, key: "fa")
        try restore("Before reconnect")
        #expect(chat.draft == "Before reconnect")

        // Words that wait for the stored draft are kept when a message is typed before it comes.
        show(asking: true, key: "ba")
        chat.draft = "Unfinished answer"
        show(asking: false, key: "ba")
        chat.draft = "Typed first"
        #expect(chat.draft == "Typed first Unfinished answer")
        try restore("Older")
        #expect(chat.draft == "Typed first Unfinished answer")
        // A stored draft that they would be saved over is kept before them.
        show(asking: true, key: "bc")
        chat.draft = "Second answer"
        try #require(chat.attachments.add(ChatDraftPicture(data: Data([1]), thumbnail: nil)))
        show(asking: false, key: "bc")
        try restore("Stored")
        #expect(chat.draft == "Stored Second answer")

        // A provider can rebuild the same conversation with a fresh destination.
        show(asking: true, key: "bc")
        chat.draft = "Still editing"
        chat.receive(Data(#"{"update":{"revision":2,"changes":[{"change":"reset","destination":"again"}]}}"#.utf8))
        #expect(chat.draft == "Stored Second answer Still editing" && chat.quote == "original")
        show(asking: true, key: "de")
        chat.draft = "Only in the previous conversation"
        chat.receive(Data(#"{"update":{"revision":2,"changes":[{"change":"reset","destination":"again"}]}}"#.utf8))
        show(asking: false, key: "ef")
        let append = try #require(log.take("chat.appendDraft"))
        #expect(append["key"] as? String == String(repeating: "de", count: 32))
        #expect(append["text"] as? String == "Only in the previous conversation")
        #expect(chat.draft.isEmpty && log.take("document.send") == nil)
    }

    @Test func `an attachment belongs to the original conversation, including a late picker result`() throws {
        func show(_ destination: String, key: String) {
            chat.receive(Data("""
            {"snapshot":{"destination":"\(destination)","revision":1,"state":"idle","facts":{"draftKey":"\(key)"},"items":[]}}
            """.utf8))
        }
        let first = String(repeating: "fa", count: 32)
        show("initial", key: first)
        let selected = chat.attachments
        let photo = ChatDraftPicture(data: Data([1]), thumbnail: nil)
        try #require(selected.add(photo))
        show("renewed", key: first)
        #expect(chat.attachments.pictures == [photo])
        show("other", key: String(repeating: "ba", count: 32))
        #expect(!selected.add(photo))
        #expect(chat.attachments.isEmpty && !chat.sendable)
        #expect(log.take("chat.send") == nil)
    }

    @Test func `late dictation follows the original draft but never sends to a replacement destination`() throws {
        let first = String(repeating: "ab", count: 32)
        let second = String(repeating: "cd", count: 32)
        func show(_ destination: String, key: String) {
            chat.receive(Data("""
            {"snapshot":{"destination":"\(destination)","revision":1,"state":"idle","facts":{"draftKey":"\(key)"},"items":[]}}
            """.utf8))
        }

        show("one", key: first)
        let target = try #require(chat.replyTarget)
        let read = try #require(log.take("chat.draft"))
        show("reconnected", key: first)
        chat.keepDictation("more", for: target)
        #expect(log.take("chat.saveDraft") == nil)
        show("resumed", key: first)
        let answer = try documentEvent("chat.result", [
            "requestId": #require(read["requestId"]), "operation": "chat.draft", "draft": ["text": "Write"],
        ])
        #expect(commands.receive(answer) == .caller)
        #expect(chat.draft == "Write more")

        let resumed = try #require(chat.replyTarget)
        show("two", key: second)
        chat.draft = "Different conversation"
        chat.keepDictation("Last words", for: resumed)
        let append = try #require(log.take("chat.appendDraft"))
        #expect(append["key"] as? String == first)
        #expect(append["text"] as? String == "Last words")
        #expect(chat.draft == "Different conversation")
        chats.keep([])
        chat.keepDictation("After sign-out", for: resumed)
        #expect(log.take("chat.appendDraft") == nil)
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
        #expect(sent["destination"] as? String == first)
        #expect(sent["literal"] as? Bool == true)
        let refusal = try documentEvent("chat.error", [
            "requestId": #require(sent["requestId"]), "operation": "chat.send", "message": "Conversation changed", "refused": true,
        ])
        #expect(commands.receive(refusal) == .caller)
        try await waitForUpdate { !self.chat.sending }
        #expect(chat.draft == "/review Read the first file")
        try #require(chat.submit())
        let retry = try await log.next("chat.send")
        #expect(retry["destination"] as? String == second)
        #expect(retry["messageId"] as? String != sent["messageId"] as? String)
        #expect(retry["literal"] as? Bool == true)
        chat.draft += "  indented"
        watching?.cancel()
        await watching?.value
        #expect(log.take("document.close") == nil)
        let accepted = try documentEvent("chat.result", ["requestId": #require(retry["requestId"]), "operation": "chat.send"])
        #expect(commands.receive(accepted) == .caller)
        _ = try await log.next("document.close")
        #expect(!chat.sending && chat.draft == "  indented")
    }

    @Test(arguments: [false, true])
    func `a late receipt never consumes the replacement editor or revives an accepted draft`(edit: Bool) async throws {
        try await open()
        let key = String(repeating: "ab", count: 32)
        func show(_ destination: String, _ key: String) throws -> Any {
            chat.receive(Data("""
            {"snapshot":{"destination":"\(destination)","revision":1,"state":"idle","facts":{"draftKey":"\(key)"},"items":[]}}
            """.utf8))
            return try #require(log.take("chat.draft")?["requestId"])
        }

        _ = try show(UUIDv7.generate(), key)
        chat.draft = "plan"
        _ = log.take("chat.saveDraft")
        try #require(chat.submit())
        let sent = try await log.next("chat.send")
        let other = try show(UUIDv7.generate(), String(repeating: "cd", count: 32))
        let saved = try documentEvent("chat.result", ["requestId": other, "operation": "chat.draft", "draft": ["text": "Other"]])
        #expect(commands.receive(saved) == .caller)
        #expect(chat.draft == "Other")
        let pending = try show(UUIDv7.generate(), key)
        if edit {
            chat.draft = "planet"
            _ = log.take("chat.saveDraft")
        }
        let accepted = try documentEvent("chat.result", ["requestId": #require(sent["requestId"]), "operation": "chat.send"])
        #expect(commands.receive(accepted) == .caller)
        let clear = try await log.next("chat.saveDraft")
        #expect(clear["key"] as? String == key)
        #expect((clear["expected"] as? [String: Any])?["text"] as? String == "plan")
        let outdated = try documentEvent("chat.result", ["requestId": pending, "operation": "chat.draft", "draft": ["text": "plan"]])
        #expect(commands.receive(outdated) == .caller)
        #expect(chat.draft == (edit ? "planet" : ""))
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
        #expect(chat.draft.isEmpty && !chat.sendable && !chat.submit())
        #expect(log.take("document.send") == nil)
        let first = try #require(chat.question)
        #expect(!chat.answer(ChatAsk(id: "second", body: .plan("Write", choices: [.go])), .plan(.go)))
        #expect(chat.answer(first, .deny(nil)))
        #expect(try sent()["ask"] as? String == "first")
        #expect(!chat.answer(first, .plan(.go)))
        chat.draft = "/model"
        #expect(chat.control(of: chat.draft) == nil)
        #expect(chat.submit())
        let command = try sent()
        #expect(command["ask"] as? String == "second")
        #expect((command["answer"] as? [String: String]) == ["kind": "deny", "text": "/model"])
        #expect(chat.question == nil && chat.canWriteMessage)
        #expect(chat.draft == "/review later" && chat.literalDraft)
        #expect(chat.quote == "Original" && chat.attachments.pictures == [picture])
        chat.receive(Data("""
        {"update":{"revision":3,"changes":[{"change":"asks","asks":[{"id":"native","body":{"kind":"terminal"}}]}]}}
        """.utf8))
        #expect(chat.question?.body == .terminal)
        #expect(!chat.canCompose && !chat.submit())
        chat.receive(Data(#"{"update":{"revision":4,"changes":[{"change":"asks","asks":[]}]}}"#.utf8))
        #expect(chat.canCompose && chat.draft == "/review later")
    }

    @Test func `form answers belong to the original question`() throws {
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
        chat.pick(["Zürich 🚃"], at: 0, for: first)
        chat.pick(["Rail"], at: 1, for: first)
        chat.releaseIdleHistory()
        show()
        #expect(chat.picks(for: first) == [0: ["Zürich 🚃"], 1: ["Rail"]])
        show(title: "When?")
        let next = try #require(chat.question)
        chat.pick(["stale"], at: 0, for: first)
        #expect(chat.picks(for: next).isEmpty)
        chat.pick(["Tomorrow"], at: 0, for: next)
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
            #expect(log.take("document.send") != nil)
        }
        show()
        reply("Wait")
        reply("Do not write")
        show()
        #expect(chat.draft == "Wait" && chat.unconfirmedAnswer?.id == "first")
        #expect(log.take("document.send") == nil)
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
        #expect(log.take("document.send") == nil)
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
            #expect(log.take("document.send") == nil)
        }
        show()
        reply("Check")
        reply("Keep")
        chat.receive(Data(#"{"answerRejected":"first"}"#.utf8))
        #expect(chat.draft == "Check" && chat.unconfirmedAnswer?.id == "first")
        chat.draft = "Edit"
        chat.receive(Data(#"{"answerRejected":"first"}"#.utf8))
        #expect(chat.draft == "Edit")
        #expect(log.take("document.send") == nil)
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
        chat.draft = "Run the linter first"
        show(asking: false)
        #expect(chat.draft == "Use the staging database Run the linter first")

        chat.draft = ""
        show(asking: true)
        chat.draft = "Never sent"
        let transport = commands.transport
        commands.transport = { _ in Int32(KODOSI_FFI_BUSY) }
        #expect(!chat.submit())
        commands.transport = transport
        show(asking: false)
        #expect(chat.draft == "Never sent")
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
        let transport = commands.transport
        commands.transport = { [log] data in
            log.append(data)
            return Int32(KODOSI_FFI_BUSY)
        }
        #expect(!chat.submit())
        #expect(chat.draft == "Wait for me" && chat.question?.id == "question")
        #expect(chat.unconfirmedAnswer == chat.question)
        #expect(chat.pendingAnswers == 0 && !chat.canWrite)
        #expect(log.take("document.send") != nil)
        commands.transport = transport
        let pipe = try await opened(log.next("document.open"), on: commands, in: links)
        #expect(!chat.submit())
        chat.receive(snapshot)
        #expect(log.take("document.send") == nil)
        #expect(chat.submit())
        #expect(chat.question == nil && chat.draft.isEmpty && chat.unconfirmedAnswer == nil)
        #expect(log.take("document.send") != nil)
        #expect(log.take("document.send") == nil)

        try links.receive(documentEvent("document.lost", ["pipe": pipe]))
        try links.receive(documentEvent("document.opened", ["pipe": pipe]))
        chat.receive(snapshot)
        #expect(chat.unconfirmedAnswer == chat.question)
        #expect(chat.draft == "Wait for me" && chat.question?.id == "question")
        #expect(log.take("document.send") == nil)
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
        #expect(log.take("document.send") == nil)
        #expect(chat.settings.first?.value == "auto")
    }

    @Test func `a failed settings change cannot reopen chat across accounts`() async throws {
        try await open()
        chat.receive(Data("""
        {"snapshot":{"destination":"01927cb7-97ae-727d-a720-751ee686bbc3","revision":1,"state":"asking","facts":{},"items":[],
        "settings":[{"key":"mode","kind":"choice","label":"Mode","value":"ask","options":["ask","auto"]}]}}
        """.utf8))
        let setting = try #require(chat.settings.first)
        let transport = commands.transport
        commands.transport = nil
        chat.set(setting, to: "auto")
        #expect(chat.settings.first?.value == "ask")
        commands.setAccount(userId: "another", epoch: 1)
        commands.transport = transport
        try await waitForUpdate { self.chat.failure != nil }
        #expect(chat.canReopen && !chat.linked)
        #expect(log.take("document.open") == nil)
        #expect(log.take("document.send") == nil)
    }

    @Test(arguments: [false, true])
    func `a close during registration leaves a watched chat able to reopen`(acknowledged: Bool) async throws {
        watching = Task { [chat] in await chat.watch() }
        let opening = try await log.next("document.open")
        let pipe = try #require(opening["pipe"] as? String)
        let reply = try documentEvent("document.result", ["operation": "document.open", "requestId": #require(opening["requestId"])])
        if acknowledged {
            _ = commands.receive(reply)
        }
        try links.receive(documentEvent("document.closed", ["pipe": pipe]))
        try #require(chat.canReopen && !chat.linked)
        chat.reopenIfNeeded()
        if !acknowledged {
            _ = commands.receive(reply)
        }
        let fresh = try await opened(log.next("document.open"), on: commands, in: links)
        #expect(fresh != pipe)
        try links.receive(documentEvent("document.closed", ["pipe": pipe]))
        chat.receive(Data(#"{"snapshot":{"destination":"01927cb7-97ae-727d-a720-751ee686bbc3","revision":1,"state":"idle","facts":{},"items":[]}}"#.utf8))
        #expect(chat.linked && !chat.canReopen)
        #expect(log.take("document.open") == nil)
    }
}
