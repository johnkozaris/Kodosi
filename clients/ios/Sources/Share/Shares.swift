import Foundation
import KodosiBridge
import notify
import Observation

/// What other apps shared with Kodosi, until the person sends it on or throws it away.
@Observable
final class Shares {
    let inbox: ShareInbox?
    private(set) var owner: ShareInbox.Owner?
    private(set) var items: [ShareInbox.Item] = []
    /// The one that is on its way.
    var sending: UUID?
    /// The person looks through them.
    var reviewing = false
    @ObservationIgnored private var signal: Int32 = -1

    init(inbox: ShareInbox?) {
        self.inbox = inbox
    }

    isolated deinit {
        if signal >= 0 { notify_cancel(signal) }
    }

    /// On iPad the app can stay active beside the one that shares, even with notifications turned off.
    func listen(_ arrived: @escaping @MainActor () -> Void) {
        notify_register_dispatch(ShareInbox.reminder, &signal, .main) { _ in
            MainActor.assumeIsolated { arrived() }
        }
    }

    func reset() {
        owner = nil
        sending = nil
        items = []
        reviewing = false
    }

    /// Reads what waits for this account. Answers whether something came that the person did not see yet.
    func read(for account: String?, reminders: Bool, unlocked: Bool) throws -> Bool {
        guard let inbox else { return false }
        let next = try inbox.bind(to: account, reminders: reminders)
        if next?.generation != owner?.generation { reset() }
        owner = next
        guard let next, unlocked else { return false }
        let found = try inbox.items(for: next)
        let arrived = found.contains { item in !item.reviewed && !items.contains { $0.id == item.id } }
        if items != found { items = found }
        if found.isEmpty { reviewing = false }
        return arrived
    }

    /// Whether this one still waits, as the person saw it.
    func holds(_ item: ShareInbox.Item) throws -> Bool {
        guard let inbox, let owner else { return false }
        return try inbox.items(for: owner).contains(item)
    }

    func save(_ item: ShareInbox.Item) throws {
        guard let inbox, let owner, owner.generation == item.generation, let index = items.firstIndex(where: { $0.id == item.id })
        else { throw RuntimeError.accountChanged }
        try inbox.publish(item, for: owner)
        items[index] = item
    }

    func discard(_ item: ShareInbox.Item) throws {
        guard let inbox, item.generation == owner?.generation else { throw RuntimeError.accountChanged }
        try inbox.remove(item)
        items.removeAll { $0.id == item.id }
        if items.isEmpty { reviewing = false }
    }
}
