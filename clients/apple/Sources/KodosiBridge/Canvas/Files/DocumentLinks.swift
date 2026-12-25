import Foundation

/// The links this device has open to sessions: documents, the browser, the screen and chats. A runtime
/// event or a lost connection reaches each of them through here.
@MainActor
public final class DocumentLinks {
    private let commands: CommandSink
    private let videoPipes: VideoPipes
    private let open = NSHashTable<DocumentLink>.weakObjects()

    public init(commands: CommandSink, videoPipes: VideoPipes = VideoPipes()) {
        self.commands = commands
        self.videoPipes = videoPipes
    }

    /// A link to one thing of a session. The browser and the screen also carry video.
    func link(to key: String, of session: String, video: Bool = false) -> DocumentLink {
        let link = DocumentLink(commands: commands, session: session, key: key, videoPipes: video ? videoPipes : nil)
        open.add(link)
        return link
    }

    public func receive(_ event: RuntimeEvent) {
        if case let .part(part) = event.frequent {
            link(of: part.pipe)?.receive(part)
        } else if let pipe = event.string("pipe") {
            link(of: pipe)?.receive(event, of: pipe)
        }
    }

    private func link(of pipe: String) -> DocumentLink? {
        open.allObjects.first { $0.pipe == pipe }
    }

    public func renewAfterLoss() {
        for link in open.allObjects {
            link.renewAfterLoss()
        }
    }
}
