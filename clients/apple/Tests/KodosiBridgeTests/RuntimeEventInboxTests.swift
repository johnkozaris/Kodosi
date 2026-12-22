import Foundation
import KodosiBridge
import Testing

@Test func `an event that does not fit makes the app start over before it reads the next one`() {
    let inbox = RuntimeEventInbox(maximumBytes: 8, maximumCount: 2)
    let event = Data([1, 1, 1])
    for _ in 0 ..< 3 {
        inbox.push(event)
    }
    inbox.push(Data([2]))
    let (dropped, events) = inbox.take()
    #expect(dropped?.events == 3 && dropped?.bytes == 9 && events == [Data([2])])
    #expect(inbox.take().dropped == nil)
}
