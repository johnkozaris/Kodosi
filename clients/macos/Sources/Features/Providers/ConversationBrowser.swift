import Foundation
import KodosiBridge
import Observation

@Observable
final class ConversationBrowser {
    var provider: Provider = .claude
    var directory = ""
    private(set) var conversations: [ProviderConversation] = []
    private(set) var selected: ProviderConversation?
    private(set) var entries: [ConversationEntry] = []
    private(set) var nextCursor: String?
    private(set) var nextBeforeByte: UInt64?
    private(set) var sourceFileBytes: UInt64 = 0
    var message: String?

    private var pageEnds: [UInt64?] = [nil]
    var pageNumber: Int { pageEnds.count }
    var canReadNewer: Bool { pageNumber > 1 }

    private var task: Task<Void, Never>?
    private var readTask: Task<Void, Never>?
    var loading: Bool { task != nil }
    var reading: Bool { readTask != nil }
    var canSearchEarlier: Bool { conversations.isEmpty && nextCursor != nil }
    var hasList: Bool { !conversations.isEmpty || (loading && nextCursor == nil) }

    private let commands: CommandSink

    init(commands: CommandSink, directory: String) {
        self.commands = commands
        self.directory = directory
    }

    func load(more: Bool = false) {
        guard !more || (nextCursor != nil && !loading) else { return }
        task?.cancel()
        if !more {
            conversations.removeAll()
            nextCursor = nil
            clearPreview()
        }
        var fields: [String: JSONValue] = [
            "provider": .string(provider.rawValue),
            "limit": .int(50), "maxBytes": .int(131_072),
        ]
        if !directory.isEmpty {
            fields["workingDirectory"] = .string(directory)
        }
        if let nextCursor {
            fields["cursor"] = .string(nextCursor)
        }
        message = nil
        task = Task { [weak self, commands] in
            defer { if !Task.isCancelled { self?.task = nil } }
            do {
                let reply = try await commands.request("provider.discoverConversations", fields)
                guard let self, !Task.isCancelled else { return }
                let page: ProviderConversationPage = try reply.value("result")
                var seen = Set(conversations.map(\.id))
                conversations.append(contentsOf: page.items.filter { seen.insert($0.id).inserted })
                if conversations.count > 1000 || (conversations.count == 1000 && page.nextCursor != nil) {
                    conversations = Array(conversations.prefix(1000))
                    nextCursor = nil
                    message = String(localized: "The list shows the first 1,000 conversations. Choose a folder to narrow it.")
                } else {
                    nextCursor = page.nextCursor
                }
            } catch {
                if !Task.isCancelled { self?.message = error.localizedDescription }
            }
        }
    }

    func select(_ conversation: ProviderConversation) {
        clearPreview()
        selected = conversation
        message = nil
        read(.latest)
    }

    enum Direction { case older, newer, latest }

    func read(_ direction: Direction) {
        guard let selected, !reading else { return }
        let end: UInt64?
        switch direction {
        case .older:
            guard let nextBeforeByte else { return }
            end = nextBeforeByte
        case .newer:
            guard canReadNewer else { return }
            end = pageEnds[pageNumber - 2]
        case .latest:
            end = nil
        }
        var fields: [String: JSONValue] = [
            "provider": .string(selected.provider.rawValue),
            "workingDirectory": .string(selected.workingDirectory),
            "nativeConversationId": .string(selected.nativeConversationId),
            "limit": .int(50), "maxBytes": .int(131_072),
        ]
        if let end {
            fields["beforeByte"] = .uint(end)
        }
        readTask = Task { [weak self, commands] in
            defer { if !Task.isCancelled { self?.readTask = nil } }
            do {
                let reply = try await commands.request("provider.readConversation", fields)
                guard let self, !Task.isCancelled else { return }
                let page: ConversationPage = try reply.value("result")
                switch direction {
                case .older: pageEnds.append(end)
                case .newer: pageEnds.removeLast()
                case .latest: pageEnds = [nil]
                }
                entries = page.entries
                sourceFileBytes = page.sourceFileBytes
                nextBeforeByte = page.nextBeforeByte
                message = page.degradedReason
            } catch {
                if !Task.isCancelled { self?.message = error.localizedDescription }
            }
        }
    }

    func cancel() {
        task?.cancel()
        task = nil
        clearPreview()
    }

    private func clearPreview() {
        readTask?.cancel()
        readTask = nil
        selected = nil
        entries.removeAll()
        nextBeforeByte = nil
        sourceFileBytes = 0
        pageEnds = [nil]
    }
}
