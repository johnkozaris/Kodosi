import Foundation
import KodosiBridge
import Testing

@Test func `an event that does not fit makes the app start over before it reads the next one`() async {
    let inbox = RuntimeEventInbox(maximumBytes: 8, maximumCount: 2)
    let event = Data([1, 1, 1])
    #expect(inbox.push(event) && inbox.push(event) && !inbox.push(event))
    #expect(inbox.push(Data([2])))
    guard case let .behind(drop)? = await inbox.next() else { Issue.record("The app does not know that it fell behind"); return }
    #expect(drop.events == 3 && drop.bytes == 9)
    #expect(await inbox.next() == .data(Data([2])))
    inbox.close()
}
