import Foundation
import Observation

public struct ProjectIssueList {
    public internal(set) var entries: [ProjectIssue] = []
    public internal(set) var failure: String?
    var request: UUID?

    public var loading: Bool { request != nil }
}

@MainActor
@Observable
public final class ProjectViewState {
    let unsent: UnsentWords
    public private(set) var pendingPost: ProjectMessage?
    public private(set) var sent = 0
    public internal(set) var finishedTasks = 0
    /// Why the last message came back.
    private var refusal: String?
    /// Why there is nothing to see of the project yet.
    public internal(set) var failure: String?
    public internal(set) var loading = false
    /// The views that show the conversation. The next one can appear before the last one is gone.
    @ObservationIgnored private var conversations = 0 {
        didSet {
            if (conversations > 0) != (oldValue > 0), followsLatest {
                readingChanged(reading)
            }
        }
    }

    public var followsLatest = true {
        didSet {
            if followsLatest != oldValue, conversations > 0 {
                readingChanged(reading)
            }
        }
    }

    public var readingMessage: String?
    public var notes: [String: String] = [:]
    public var showsDone = false
    public var repositoryFilter: String?
    public internal(set) var issues: [String: ProjectIssueList] = [:]

    @ObservationIgnored var readingChanged: (Bool) -> Void = { _ in }

    init(commands: CommandSink) {
        unsent = UnsentWords(commands: commands)
    }

    /// The message that the person writes.
    public var message: String {
        get { unsent.text }
        set { unsent.text = newValue }
    }

    public func showConversation() {
        conversations += 1
    }

    public func hideConversation() {
        conversations -= 1
    }

    private var reading: Bool {
        conversations > 0 && followsLatest
    }

    public var sending: Bool {
        pendingPost != nil
    }

    public var canPost: Bool {
        !sending && !unsent.isBlank
    }

    /// Why the last message came back, for as long as the person has it in the box.
    public var returned: String? {
        canPost ? refusal : nil
    }

    public func forgetReturned() {
        refusal = nil
    }

    public func canSaveNote(for task: ProjectTask) -> Bool {
        guard let note = notes[task.id]?.trimmingCharacters(in: .whitespacesAndNewlines) else { return false }
        return !note.isEmpty && note != task.note
    }

    public func displayedMessages(_ confirmed: [ProjectMessage]) -> [ProjectMessage] {
        guard let pendingPost else { return confirmed }
        return confirmed + [pendingPost]
    }

    func beginPost(_ message: ProjectMessage) {
        pendingPost = message
        refusal = nil
        followsLatest = true
    }

    func confirmPost(_ id: String) {
        guard pendingPost?.id == id else { return }
        pendingPost = nil
        sent += 1
    }

    /// The message comes back before what was written since.
    func returnPost(_ id: String, _ message: MessageWords, because reason: String) {
        guard pendingPost?.id == id else { return }
        pendingPost = nil
        unsent.returned(message)
        refusal = reason
    }
}
