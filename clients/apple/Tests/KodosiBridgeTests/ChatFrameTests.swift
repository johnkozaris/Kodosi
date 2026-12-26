import Foundation
@testable import KodosiBridge
import Testing

@MainActor
@Test func `idle eviction preserves drafts and waits for a snapshot`() {
    let chats = chatStore()
    let chat = chats.chat("session")
    let snapshot = Data(#"""
    {"snapshot":{"destination":"01927cb7-97ae-727d-a720-751ee686bbc3","revision":1,"state":"working","facts":{},"items":[
        {"id":"a","at":1,"body":{"kind":"text","text":"First","live":true}}
    ]}}
    """#.utf8)
    chat.receive(snapshot)
    chat.quote = "A passage"
    chat.write("An unfinished reply")
    #expect(chat.writing("a")?.text == "First")
    chat.releaseIdleHistory()
    #expect(chat.items.isEmpty && chat.writing("a") == nil)
    let update = Data(#"{"update":{"revision":2,"changes":[{"change":"text","id":"a","text":" part"}]}}"#.utf8)
    chat.receive(update)
    #expect(!chat.loaded)
    chat.receive(snapshot)
    chat.receive(update)
    #expect(chat.writing("a")?.text == "First part")
    #expect(chat.draft == "An unfinished reply" && chat.quote == "A passage")
}

@Test func `permission rules retain their scope`() throws {
    for session in [true, false] {
        let body = """
        {"kind":"permission","tool":{"kind":"command","name":"shell","state":"asking"},
         "always":{"kind":"rule","text":"python3","session":\(session)}}
        """
        let decoded = try JSONDecoder().decode(AskBody.self, from: Data(body.utf8))
        guard case let .permission(_, offer?, _, _) = decoded else {
            Issue.record("Expected a rule")
            return
        }
        #expect(offer.target == .rule("python3"))
        #expect(offer.session == session)
    }
}

@MainActor
@Test func `interleaved tool deltas respect UTF-16 clip boundaries`() throws {
    let chats = chatStore()
    let chat = chats.chat("session")
    chat.receive(Data(#"""
    {"snapshot":{"destination":"01927cb7-97ae-727d-a720-751ee686bbc3","revision":1,"state":"working","facts":{},"items":[
        {"id":"c","at":1,"body":{"kind":"tool","tool":{"name":"shell","kind":"command","state":"running",
         "detail":{"kind":"command","command":"list","output":"🙂a middle","background":true}}}},
        {"id":"p","at":2,"body":{"kind":"tool","tool":{"name":"plan","kind":"plan","state":"running","detail":{"kind":"plan","text":"α"}}}}
    ]}}
    """#.utf8))
    chat.receive(Data(#"""
    {"update":{"revision":2,"changes":[
        {"change":"toolText","id":"c","text":"🧑β","clip":{"head":3,"tail":3,"separator":"\n…\n"}},
        {"change":"toolText","id":"p","text":"β"}
    ]}}
    """#.utf8))
    try #require(chat.items.count == 2)
    guard case let .tool(command) = chat.items[0].body, case let .tool(plan) = chat.items[1].body else {
        Issue.record("Expected a command and a plan")
        return
    }
    #expect(command.detail == .command(command: "list", output: "🙂a\n…\n🧑β", background: true))
    #expect(plan.detail == .plan("αβ"))
}

@MainActor
@Test func `streamed replies match the reconnect snapshot`() throws {
    let url = URL(filePath: #filePath).deletingLastPathComponent()
        .appending(path: "../../../../runtime/src/chat/fixtures/clients/replies.jsonl")
    var frames = try Data(contentsOf: url).split(separator: 10).makeIterator()
    let chats = chatStore()
    let chat = chats.chat("session")
    func next() throws {
        let frame = frames.next()
        try chat.receive(#require(frame))
    }
    try next()
    #expect(chat.now == nil)
    try next()
    #expect(chat.now == .retrying)
    let writing = try #require(chat.writing("middle")?.text)
    try next()
    #expect(chat.now == nil)
    let settled = chat.items
    let rows = chat.transcript(observing: false).rows
    #expect(settled.first { $0.id == "middle" }?.body == .text(writing, live: false))
    try next()
    #expect(chat.items == settled && chat.transcript(observing: false).rows == rows)
    try next()
    let stopped = chat.transcript(observing: false).rows
    #expect(stopped.last?.end?.how == .stopped)
    #expect(stopped.contains { $0.work?.failed == 1 })
    guard case let .person(question, _)? = chat.items.first?.body else {
        Issue.record("Expected a question from a note")
        return
    }
    #expect(question.fromNote?.name == "Whales" && question.fromNote?.text == "They sing at night.")
}
