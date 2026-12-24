import Foundation

/// The chats of the sessions this device lists. A session has one chat, kept while the session is listed.
@MainActor
public final class ChatStore {
    private let commands: CommandSink
    private let links: DocumentLinks
    private var chats: [String: SessionChat] = [:]
    private let pressure = DispatchSource.makeMemoryPressureSource(eventMask: [.warning, .critical], queue: .main)

    public init(commands: CommandSink, links: DocumentLinks) {
        self.commands = commands
        self.links = links
        pressure.setEventHandler { [weak self] in
            MainActor.assumeIsolated {
                ChatPictureLoads.releaseMemory()
                for chat in (self?.chats ?? [:]).values {
                    chat.releaseIdleHistory()
                }
            }
        }
        pressure.resume()
    }

    isolated deinit {
        pressure.cancel()
    }

    public func chat(_ session: String) -> SessionChat {
        if let chat = chats[session] {
            return chat
        }
        let chat = SessionChat(store: self, session: session, commands: commands)
        chats[session] = chat
        return chat
    }

    /// Forgets the chats of sessions that are no longer listed.
    public func keep(_ sessions: Set<String>) {
        for id in chats.keys where !sessions.contains(id) {
            chats.removeValue(forKey: id)?.retire()
        }
        if sessions.isEmpty { ChatPictureLoads.releaseMemory() }
    }

    /// An open interrupted before its answer left the view watching without a link to renew.
    public func reopenWatched() {
        for chat in chats.values {
            chat.reopenIfNeeded()
        }
    }

    func link(of session: String) -> DocumentLink {
        links.link(to: "chat", of: session)
    }

    /// Gives these words to this agent, in this run of the session and nowhere else.
    public func prompt(_ words: String, for agent: String, in session: RuntimeSession) async throws {
        _ = try await commands.request("chat.prompt", [
            "sessionId": .string(session.id), "incarnationId": .string(session.incarnationId), "agent": .string(agent), "text": .string(words),
        ])
    }
}
