import Foundation
import KodosiKit
import Observation
import UniformTypeIdentifiers

@MainActor
@Observable
public final class DraftAttachments {
    public static let mostFiles = Int(KODOSI_MESSAGE_MAX_FILES)
    public static let mostBytes = Int(KODOSI_MESSAGE_MAX_BYTES)

    public enum Refusal: Equatable, Sendable {
        case unreadable, full, said(String)
    }

    public private(set) var pictures: [ChatDraftPicture] = []
    public private(set) var files: [ChatDraftFile] = []
    public private(set) var preparing = 0
    public private(set) var inFlight: Set<UUID> = []
    public internal(set) var refusal: Refusal?
    @ObservationIgnored private var readying: Task<Void, Never>?
    @ObservationIgnored private var discarded = false

    public init() {}

    public var room: Int {
        Self.mostFiles - pictures.count - files.count - preparing
    }

    public var isEmpty: Bool {
        pictures.isEmpty && files.isEmpty && preparing == 0
    }

    private var remainingBytes: Int {
        Self.mostBytes - pictures.reduce(0) { $0 + $1.data.count } - files.reduce(0) { $0 + $1.bytes }
    }

    public func takes(_ picture: ChatDraftPicture) -> Bool {
        !discarded && room > 0 && picture.data.count <= remainingBytes
    }

    public func add(_ picture: ChatDraftPicture) -> Bool {
        guard takes(picture) else { return false }
        pictures.append(picture)
        return true
    }

    public func attach(_ load: @escaping () async throws -> Data?) {
        prepare(load) { await ChatDraftPicture.ready($0).map(Attached.picture) ?? .refused(.unreadable) }
    }

    public func attach(file load: @escaping () async throws -> URL, copied: Bool) {
        prepare(load) { try await Self.file($0, copied: copied) }
    }

    @concurrent
    private static func file(_ url: URL, copied: Bool) async throws -> Attached {
        var kept = false
        defer { if copied, !kept { FileCopy.remove([url]) } }
        let source = try FileCopy.Source(url)
        let type = try? url.resolvingSymlinksInPath().resourceValues(forKeys: [.contentTypeKey]).contentType
        if type?.conforms(to: .image) == true, let picture = try await ChatDraftPicture.ready(source.data()) {
            return .picture(picture)
        }
        kept = true
        return .file(ChatDraftFile(url: url, bytes: source.bytes, copied: copied))
    }

    public func prepared() async {
        await readying?.value
    }

    private enum Attached: Sendable {
        case picture(ChatDraftPicture), file(ChatDraftFile), refused(Refusal)
    }

    private func prepare<T: Sendable>(_ load: @escaping () async throws -> T, attach: @escaping (T) async throws -> Attached) {
        guard !discarded else { return }
        guard room > 0 else {
            refusal = .full
            return
        }
        preparing += 1
        refusal = nil
        let earlier = readying
        let loading = Task { try await load() }
        readying = Task {
            await earlier?.value
            let attached: Attached
            do { attached = try await attach(loading.value) }
            catch { attached = .refused(.said(error.localizedDescription)) }
            guard !discarded else {
                if case let .file(file) = attached {
                    ChatDraftFile.discard([file])
                }
                return
            }
            preparing -= 1
            switch attached {
            case let .picture(picture):
                if !add(picture) { refusal = .full }
            case let .file(file) where file.bytes <= remainingBytes:
                files.append(file)
            case let .file(file):
                ChatDraftFile.discard([file])
                refusal = .full
            case let .refused(why): refusal = why
            }
        }
    }

    /// Keep the staged files alive while the host is reading them. New additions
    /// remain independently editable during that send.
    func holdForSend() {
        inFlight = Set(pictures.map(\.id) + files.map(\.id))
    }

    func finishSend() {
        inFlight.removeAll()
        if discarded { sent(pictures, files) }
    }

    public func remove(_ picture: ChatDraftPicture) {
        guard !inFlight.contains(picture.id) else { return }
        pictures.removeAll { $0 == picture }
        refusal = nil
    }

    public func remove(_ file: ChatDraftFile) {
        guard !inFlight.contains(file.id), files.contains(file) else { return }
        files.removeAll { $0 == file }
        ChatDraftFile.discard([file])
        refusal = nil
    }

    func sent(_ pictures: [ChatDraftPicture], _ files: [ChatDraftFile]) {
        self.pictures.removeAll(where: pictures.contains)
        self.files.removeAll(where: files.contains)
        ChatDraftFile.discard(files)
    }

    func discard() {
        discarded = true
        preparing = 0
        readying = nil
        refusal = nil
        if inFlight.isEmpty { sent(pictures, files) }
    }
}
