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

@Test func `the runtime hears who works in a terminal, and a keyboard that came back by itself claims nothing`() throws {
    let defaults = try #require(EphemeralUserDefaults(prefix: "TerminalFocus"))
    let settings = DesktopSettings(defaults: defaults).terminalSettings
    var told: [JSONValue] = []
    let commands = CommandSink()
    commands.transport { data in
        if let command = try? JSONDecoder().decode(JSONValue.self, from: data) { told.append(command) }
        return 0
    }
    let terminals = LiveTerminals(runtime: RuntimeHandle(), commands: commands, style: { KodosiTerminalStyle.make(settings: settings, look: $0) })
    let session = try runtimeSession(kind: "local", connection: "local")
    terminals.reconcile(with: [session])
    let terminal = terminals.terminal(of: session.id)
    let (first, second) = (UUID(), UUID())
    terminal.focus(by: first, returning: true)
    terminal.focus(by: second, returning: true)
    terminal.focus(by: first)
    terminal.unfocus(by: first)
    terminal.unfocus(by: second)
    #expect(told.map { $0["type"] } == ["session.focus", "session.focus", "session.blur"])
    #expect(told.map { $0["returning"] } == [true, nil, nil])
    terminals.release(session.id)
}
