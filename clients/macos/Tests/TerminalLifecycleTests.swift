import Foundation
import KodosiBridge
@testable import KodosiDesktopCore
import KodosiTerminal
@testable import KodosiTerminalSessions
import Testing

@Test func `a terminal without a view lets its line go and never closes the session`() throws {
    let defaults = try #require(EphemeralUserDefaults(prefix: "RendererRelease"))
    let commands = CommandSink { _ in Issue.record("A session closes only when a person closes it"); return 0 }
    let settings = DesktopSettings(defaults: defaults).terminalSettings
    let terminals = LiveTerminals(runtime: RuntimeHandle(), commands: commands, style: { KodosiTerminalStyle.make(settings: settings, look: $0) })
    let session = try runtimeSession(kind: "local", connection: "local")
    terminals.reconcile(with: [session])
    let first = terminals.terminal(of: session.id)
    terminals.release(session.id)
    #expect(!first.connection.isOpen && terminals[session.id] == nil)
    let reopened = terminals.terminal(of: session.id)
    #expect(reopened !== first && reopened.connection.isOpen && reopened.incarnation == session.incarnationId)
    terminals.release(session.id)
}

@Test func `a terminal that the runtime refuses twice gives up the keyboard until the person works in it`() throws {
    let defaults = try #require(EphemeralUserDefaults(prefix: "TerminalFocus"))
    let settings = DesktopSettings(defaults: defaults).terminalSettings
    var focuses: [JSONValue] = []
    let commands = CommandSink()
    commands.transport { data in
        if let command = try? JSONDecoder().decode(JSONValue.self, from: data), command["type"] == "session.focus" { focuses.append(command) }
        return 0
    }
    let terminals = LiveTerminals(runtime: RuntimeHandle(), commands: commands, style: { KodosiTerminalStyle.make(settings: settings, look: $0) })
    let session = try runtimeSession(kind: "local", connection: "local")
    terminals.reconcile(with: [session])
    let terminal = terminals.terminal(of: session.id)
    let view = UUID()
    func answer(_ accepted: Bool) throws {
        try terminal.receive(.focus(request: #require(focuses.last?["requestId"]?.stringValue), accepted: accepted))
    }
    terminal.focus(by: view, returning: true)
    terminal.act()
    try answer(true)
    #expect(focuses.map { $0["returning"] } == [true, nil])
    try answer(false)
    try answer(false)
    #expect(focuses.count == 3)
    terminal.focus(by: view, returning: true)
    #expect(focuses.count == 3)
    terminal.focus(by: view)
    #expect(focuses.count == 4)
    terminals.release(session.id)
}
