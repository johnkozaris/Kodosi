import Foundation
import Observation

/// What a computer answers to a request about a session's canvas.
struct CanvasAnswer: Decodable {
    let answer: String
    let key: String?
    let revision: UInt64?
    let total: UInt64?
    let data: String?
}

extension CommandSink {
    func askCanvas(of session: String, _ request: JSONValue) async throws -> CanvasAnswer {
        let event = try await self.request("canvas.request", ["sessionId": .string(session), "request": request])
        return try event.value("answer", as: CanvasAnswer.self)
    }
}

/// The content of the files on a canvas. It comes from the session's computer in parts, and stays while the file does.
@MainActor
@Observable
public final class CanvasFiles {
    private struct File: Hashable {
        let session: String
        let key: String
        let preview: Bool
        var revision: UInt64
    }

    private struct Reading {
        let task: Task<(UInt64, Data), any Error>
        var readers = 1
    }

    private static let mostBytes = 64 * 1024 * 1024
    private static let mostFiles = 64

    private let commands: CommandSink
    private var progress: [File: Double] = [:]
    /// The oldest first.
    @ObservationIgnored private var stored: [(file: File, data: Data)] = []
    @ObservationIgnored private var reading: [File: Reading] = [:]
    @ObservationIgnored private var observed: [String: CanvasStore.Observed] = [:]

    init(commands: CommandSink) {
        self.commands = commands
    }

    func observe(_ sessions: [String: CanvasStore.Observed]) {
        observed = sessions
        stored.removeAll { !keeps($0.file) }
        for (file, read) in reading where sessions[file.session] == nil {
            read.task.cancel()
        }
    }

    func release() {
        stored.removeAll()
    }

    public func stored(_ item: CanvasItem, in session: String) -> Data? {
        let file = File(session: session, key: item.key, preview: item.hasPreview, revision: item.revision)
        return stored.last { $0.file == file }?.data
    }

    /// How much of a file that comes now is here.
    public func progress(of key: String, in session: String) -> Double? {
        progress.first { $0.key.session == session && $0.key.key == key }?.value
    }

    public func source(of item: CanvasItem, in session: String) async throws -> Data {
        try await fetch(File(session: session, key: item.key, preview: false, revision: item.revision)).data
    }

    public func content(of item: CanvasItem, in session: String) async throws -> (revision: UInt64, data: Data) {
        try await fetch(File(session: session, key: item.key, preview: item.hasPreview, revision: item.revision))
    }

    /// What the browser shows now, as a picture that the browser takes itself.
    public func browser(in session: String) async throws -> Data {
        let now = UInt64(Date.now.timeIntervalSince1970 * 1000)
        let picture = File(session: session, key: CanvasShown.browserKey, preview: false, revision: now)
        defer { progress[picture] = nil }
        return try await read(picture).1
    }

    private func fetch(_ file: File) async throws -> (revision: UInt64, data: Data) {
        try Task.checkCancellation()
        if let index = stored.lastIndex(where: { $0.file == file }) {
            let entry = stored.remove(at: index)
            stored.append(entry)
            return (file.revision, entry.data)
        }
        let task: Task<(UInt64, Data), any Error>
        if let current = reading[file], !current.task.isCancelled {
            task = current.task
            reading[file]?.readers += 1
        } else {
            task = Task {
                let (revision, data) = try await read(file)
                var received = file
                received.revision = revision
                store(received, data)
                return (revision, data)
            }
            reading[file] = Reading(task: task)
        }
        defer {
            if reading[file]?.task == task {
                reading[file] = nil
                progress[file] = nil
            }
        }
        return try await withTaskCancellationHandler {
            let result = try await task.value
            try Task.checkCancellation()
            return result
        } onCancel: {
            Task { @MainActor in
                guard self.reading[file]?.task == task else { return }
                self.reading[file]?.readers -= 1
                if self.reading[file]?.readers == 0 { task.cancel() }
            }
        }
    }

    private func read(_ file: File) async throws -> (UInt64, Data) {
        var revision = file.revision
        var data = Data()
        var total: UInt64?
        for _ in 0 ..< 4 {
            while total.map({ UInt64(data.count) < $0 }) ?? true {
                let answer = try await commands.askCanvas(of: file.session, .object([
                    "type": "read", "key": .string(file.key), "preview": .bool(file.preview),
                    "revision": .uint(revision), "offset": .uint(UInt64(data.count)),
                ]))
                try Task.checkCancellation()
                if answer.answer == "stale", let newer = answer.revision {
                    revision = newer
                    data = Data()
                    total = nil
                    break
                }
                guard let size = answer.total, let part = answer.data.flatMap({ Data(base64Encoded: $0) }), !part.isEmpty || size == 0
                else { throw CanvasError.unreadable }
                data.append(part)
                total = size
                progress[file] = size > 0 ? Double(data.count) / Double(size) : 1
            }
            if let total, UInt64(data.count) == total {
                return (revision, data)
            }
        }
        throw CanvasError.unreadable
    }

    private func keeps(_ file: File) -> Bool {
        guard let session = observed[file.session] else { return false }
        // A disconnected computer can temporarily omit its files.
        return !session.connected || session.canvas?.items.contains {
            $0.key == file.key && $0.revision <= file.revision && !$0.missing
        } == true
    }

    private func store(_ file: File, _ data: Data) {
        guard keeps(file), data.count <= Self.mostBytes else { return }
        if let index = stored.firstIndex(where: {
            $0.file.session == file.session && $0.file.key == file.key && $0.file.preview == file.preview
        }) {
            guard stored[index].file.revision <= file.revision else { return }
            stored.remove(at: index)
        }
        stored.append((file, data))
        var bytes = stored.reduce(0) { $0 + $1.data.count }
        while bytes > Self.mostBytes || stored.count > Self.mostFiles {
            bytes -= stored.removeFirst().data.count
        }
    }
}
