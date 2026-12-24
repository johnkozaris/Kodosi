import Foundation
@testable import KodosiApp
import Testing

@MainActor
struct TypeAheadTests {
    private let ahead = TypeAhead<Character>()

    /// Types the words with a tenth of a second between the keys. Answers with those that went on to the window.
    private func type(_ words: String, at start: TimeInterval) -> String {
        var passed = ""
        for (index, key) in words.enumerated() where !ahead.takes(key, at: start + Double(index) / 10, endsLine: key == "\r") {
            passed.append(key)
        }
        return passed
    }

    @Test func `a line typed at a session that is not ready arrives there whole and once`() {
        ahead.hold(for: "a")
        #expect(type("ls\r", at: 0).isEmpty)
        #expect(ahead.arrive(at: "b").isEmpty)
        #expect(String(ahead.arrive(at: "a")) == "ls\r")
        #expect(ahead.arrive(at: "a").isEmpty)
        #expect(type("pwd\r", at: 1) == "pwd\r")
    }

    @Test func `words for one session never reach the one that is picked next`() {
        ahead.hold(for: "a")
        #expect(type("ls\r", at: 0).isEmpty)
        ahead.hold(for: "b")
        #expect(ahead.arrive(at: "a").isEmpty && ahead.arrive(at: "b").isEmpty)
    }

    @Test func `the end of a line whose start came too early never runs`() {
        ahead.hold(for: "a")
        #expect(type("ec", at: 0).isEmpty)
        ahead.giveUp()
        #expect(type("ho", at: 0.2) == "ho")
        #expect(ahead.arrive(at: "a").isEmpty)
        #expect(type(" hi\r", at: 0.4).isEmpty)
        #expect(type("ls\r", at: 0.8) == "ls\r")
    }

    @Test func `a session that is picked again does not get the end of a lost line`() {
        ahead.hold(for: "started")
        #expect(type("ec", at: 0).isEmpty)
        ahead.giveUp()
        #expect(type("ho", at: 0.2) == "ho")
        ahead.follow("started", to: "a")
        ahead.hold(for: "a")
        #expect(type(" hi\rls\r", at: 0.4).isEmpty)
        #expect(String(ahead.arrive(at: "a")) == "ls\r")
    }

    @Test func `an answer that was typed blindly never goes in, nor does its end`() {
        ahead.hold(for: "a")
        #expect(type("ye", at: 0).isEmpty)
        #expect(ahead.arrive(at: "a", takes: false).isEmpty)
        #expect(type("s\r", at: 0.2).isEmpty)
        #expect(type("no\r", at: 0.5) == "no\r")
    }

    @Test func `the end of a line that began while the connection was gone never runs`() {
        ahead.lose(for: "a")
        #expect(type("rm -r ol", at: 10) == "rm -r ol")
        #expect(ahead.arrive(at: "a").isEmpty)
        #expect(type("d\r", at: 10.8).isEmpty)
        #expect(type("ls\r", at: 11) == "ls\r")
    }

    @Test func `a person who starts again after a while is heard`() {
        ahead.hold(for: "a")
        #expect(type("ec", at: 0).isEmpty)
        ahead.giveUp()
        #expect(ahead.arrive(at: "a").isEmpty)
        #expect(type("ls\r", at: 2) == "ls\r")
    }
}
