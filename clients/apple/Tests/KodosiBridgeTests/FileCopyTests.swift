import Foundation
@testable import KodosiBridge
import Testing

@Test func `dropped words and a dropped link go as their text, not as files`() async throws {
    let words = NSItemProvider(object: "git status" as NSString)
    let link = try NSItemProvider(object: #require(URL(string: "https://kodosi.com/docs")) as NSURL)
    #expect(words.fileType == nil && words.pictureType == nil)
    #expect(link.fileType == nil && link.pictureType == nil)
    #expect(await FileCopy.words(of: words) == "git status")
    #expect(await FileCopy.words(of: link) == "https://kodosi.com/docs")
}

@Test func `staging rejects changed lengths and nonregular image paths`() throws {
    let source = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString + ".jpg")
    defer { try? FileManager.default.removeItem(at: source) }
    try Data([1, 2, 3]).write(to: source)
    for count in [1, 5, 64 * 1024 * 1024] {
        let input = try FileCopy.Source(source)
        let writer = try FileHandle(forWritingTo: source)
        try writer.truncate(atOffset: UInt64(count))
        try writer.close()
        #expect(throws: (any Error).self) { try input.data() }
    }
    #expect(throws: (any Error).self) { try FileCopy.Source(source) }
    #expect(throws: (any Error).self) { try FileCopy.Source(source.deletingLastPathComponent()) }
}

@MainActor
@Test func `a discarded draft releases only its staged files after a send`() async throws {
    let source = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString + ".txt")
    defer { try? FileManager.default.removeItem(at: source) }
    try Data("keep".utf8).write(to: source)
    let draft = DraftAttachments()
    draft.attach(file: { try await FileCopy.make(of: source) }, copied: true)
    draft.attach(file: { source }, copied: false)
    await draft.prepared()
    let copy = try #require(draft.files.first(where: \.copied)?.url)
    defer { FileCopy.remove([copy]) }
    draft.holdForSend()
    draft.discard()
    #expect(try Data(contentsOf: copy) == Data("keep".utf8))
    draft.finishSend()
    #expect(!FileManager.default.fileExists(atPath: copy.path))
    #expect(try Data(contentsOf: source) == Data("keep".utf8))
}
