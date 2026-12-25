import Foundation
import KodosiKit
@testable import KodosiTerminalSessions
import Testing

struct TerminalInputTests {
    @Test func `typing goes only to the screen that the person sees`() {
        let line = TerminalConnection(send: { _, _ in Int32(KODOSI_FFI_OK) }, failed: { _ in })
        let (view, second) = (UUID(), UUID())
        line.allowInput(true, by: view)
        #expect(!line.takesInput)
        #expect(line.attach(1) == .connect && line.attach(2) == .refresh)
        #expect(!line.restored(1) && !line.takesInput)
        #expect(line.restored(2) && line.takesInput)
        line.allowInput(true, by: second)
        line.allowInput(false, by: view)
        #expect(line.takesInput)
        line.allowInput(false, by: second)
        #expect(!line.takesInput)
        line.allowInput(true, by: view)
        #expect(line.takesInput && line.attach(3) == .refresh && !line.takesInput)
        line.close()
        #expect(!line.restored(3) && !line.takesInput)
    }
}
