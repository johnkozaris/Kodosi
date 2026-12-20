import Darwin
import Foundation
import KodosiKit

nonisolated struct ShareInbox: Sendable {
    struct Owner: Codable, Equatable, Sendable {
        let account: String
        let generation: UUID
        var reminders: Bool?
    }

    struct Item: Codable, Equatable, Identifiable, Sendable {
        let id: UUID
        let generation: UUID
        let created: TimeInterval
        var text = ""
        var names: [String] = []
        var attempted: String?
        var reviewed = false
        var damaged = false

        var date: Date { Date(timeIntervalSince1970: created) }
        var expires: Date { date.addingTimeInterval(TimeInterval(ShareInbox.lifetime)) }

        /// Expiry only needs seconds. The inbox uses the full timestamp to order fast arrivals.
        fileprivate var directory: String {
            "\(Int(exactly: created.rounded(.down)) ?? 0)-\(id.uuidString)"
        }
    }

    enum Failure: LocalizedError {
        case signedOut, full, tooLarge, longText, unreadable

        var errorDescription: String? {
            switch self {
            case .signedOut: String(localized: "Open Kodosi and sign in before sharing.", table: "Share")
            case .full: String(localized: "Open Pending shares in Kodosi to make room.", table: "Share")
            case .tooLarge: String(localized: "Share fewer items or smaller files.", table: "Share")
            case .longText: String(localized: "Shorten the shared text or your message.", table: "Share")
            case .unreadable: String(localized: "Kodosi could not read this share.", table: "Share")
            }
        }
    }

    static let maxText = 24 * 1024
    static let maxFiles = Int(KODOSI_MESSAGE_MAX_FILES)
    static let maxBytes = Int(KODOSI_MESSAGE_MAX_BYTES)
    static let reminder = "com.kodosi.mobile.share.pending"
    private static let maxItems = 4
    private static let lifetime = 7 * 24 * 3600
    private static var permissions: [FileAttributeKey: Any] {
        [.posixPermissions: 0o700, .protectionKey: FileProtectionType.complete]
    }

    static var shared: Self? {
        FileManager.default.containerURL(forSecurityApplicationGroupIdentifier: "group.com.kodosi.mobile")
            .map { Self(root: $0.appending(path: "Shares", directoryHint: .isDirectory)) }
    }

    let root: URL
    private var ownerFile: URL {
        root.appending(path: "owner")
    }

    private var manager: FileManager {
        .default
    }

    func owner() throws -> Owner? {
        try locked { try readOwner() }
    }

    func bind(to account: String?, reminders: Bool = false) throws -> Owner? {
        try locked {
            let old = try readOwner()
            if old != nil, old?.account != account {
                try manager.removeItem(at: ownerFile)
            }
            let kept = old?.account == account ? old : nil
            for entry in try manager.contentsOfDirectory(at: root, includingPropertiesForKeys: nil)
                where UUID(uuidString: entry.lastPathComponent).map({ $0 != kept?.generation }) == true
            {
                try manager.removeItem(at: entry)
            }
            if var kept {
                if kept.reminders != reminders {
                    kept.reminders = reminders
                    try write(kept, to: ownerFile)
                }
                return kept
            }
            guard let account else { return nil }
            let owner = Owner(account: account, generation: UUID(), reminders: reminders)
            try manager.createDirectory(at: directory(owner.generation), withIntermediateDirectories: false, attributes: Self.permissions)
            try write(owner, to: ownerFile)
            return owner
        }
    }

    func begin(for owner: Owner, now: Date = .now) throws -> Item {
        try locked {
            try verify(owner)
            guard try directories(for: owner, now: now).count < Self.maxItems else { throw Failure.full }
            let item = Item(id: UUID(), generation: owner.generation, created: now.timeIntervalSince1970)
            try manager.createDirectory(at: folder(item), withIntermediateDirectories: false, attributes: Self.permissions)
            return item
        }
    }

    func publish(_ item: Item, for owner: Owner) throws {
        try locked {
            try verify(owner)
            guard item.generation == owner.generation, Self.valid(item) else { throw Failure.unreadable }
            try write(item, to: folder(item).appending(path: "item"))
        }
    }

    func items(for owner: Owner, now: Date = .now) throws -> [Item] {
        try locked {
            try verify(owner)
            return try directories(for: owner, now: now).compactMap { folder -> Item? in
                let file = folder.appending(path: "item")
                guard manager.fileExists(atPath: file.path) else { return nil }
                if let item = try? JSONDecoder().decode(Item.self, from: Data(contentsOf: file)),
                   item.directory == folder.lastPathComponent, item.generation == owner.generation, Self.valid(item)
                {
                    return item
                }
                // A damaged record must not hide the rest of the inbox or identify another directory.
                let parts = folder.lastPathComponent.split(separator: "-", maxSplits: 1)
                guard parts.count == 2, let created = Int(parts[0]), let id = UUID(uuidString: String(parts[1])) else { return nil }
                let damaged = Item(id: id, generation: owner.generation, created: TimeInterval(created), reviewed: true, damaged: true)
                return damaged.directory == folder.lastPathComponent ? damaged : nil
            }.sorted { ($0.created, $0.id.uuidString) < ($1.created, $1.id.uuidString) }
        }
    }

    func remove(_ item: Item) throws {
        try locked {
            let folder = folder(item)
            if manager.fileExists(atPath: folder.path) {
                try manager.removeItem(at: folder)
            }
        }
    }

    func files(of item: Item) -> [URL] {
        if item.damaged {
            return (0 ..< Self.maxFiles).compactMap { index in
                let part = folder(item).appending(path: "\(index)", directoryHint: .isDirectory)
                guard let files = try? manager.contentsOfDirectory(at: part, includingPropertiesForKeys: nil), files.count == 1,
                      let file = files.first, Self.validName(file.lastPathComponent),
                      (try? file.resourceValues(forKeys: [.isRegularFileKey]))?.isRegularFile == true else { return nil }
                return file
            }
        }
        return item.names.enumerated().map { index, name in folder(item).appending(path: "\(index)", directoryHint: .isDirectory).appending(path: name) }
    }

    private func destination(_ name: String, index: Int, into item: Item) throws -> URL {
        guard Self.validName(name), (0 ..< Self.maxFiles).contains(index) else { throw Failure.unreadable }
        let directory = folder(item).appending(path: "\(index)", directoryHint: .isDirectory)
        try manager.createDirectory(at: directory, withIntermediateDirectories: false, attributes: Self.permissions)
        return directory.appending(path: name)
    }

    func store(_ data: Data, name: String, index: Int, into item: Item, remaining: Int) throws -> Int {
        guard (0 ... Self.maxBytes).contains(remaining), data.count <= remaining else { throw Failure.tooLarge }
        let file = try destination(name, index: index, into: item)
        try data.write(to: file, options: [.withoutOverwriting, .completeFileProtection])
        try manager.setAttributes([.posixPermissions: 0o600], ofItemAtPath: file.path)
        return data.count
    }

    func copy(_ source: URL, name: String, index: Int, into item: Item, remaining: Int, external: Bool = false) throws -> Int {
        guard source.isFileURL, (0 ... Self.maxBytes).contains(remaining) else { throw Failure.unreadable }
        let path = try physicalPath(source)
        if external {
            // A URL supplied by a share host must not grant access to either of our private containers.
            let home = try physicalPath(.homeDirectory) + "/"
            let temporary = try physicalPath(manager.temporaryDirectory) + "/"
            let group = try physicalPath(root.deletingLastPathComponent()) + "/"
            guard !path.hasPrefix(group), !path.hasPrefix(home) || path.hasPrefix(temporary) else { throw Failure.unreadable }
        }
        let descriptor = open(path, O_RDONLY | O_CLOEXEC | O_NOFOLLOW_ANY | O_NONBLOCK)
        guard descriptor >= 0 else { throw Failure.unreadable }
        let input = FileHandle(fileDescriptor: descriptor, closeOnDealloc: true)
        defer { try? input.close() }
        var attributes = stat()
        guard fstat(descriptor, &attributes) == 0, attributes.st_mode & S_IFMT == S_IFREG else { throw Failure.unreadable }
        guard attributes.st_size <= remaining else { throw Failure.tooLarge }
        let destination = try destination(name, index: index, into: item)
        try Data().write(to: destination, options: [.withoutOverwriting, .completeFileProtection])
        try manager.setAttributes([.posixPermissions: 0o600], ofItemAtPath: destination.path)
        let output = try FileHandle(forWritingTo: destination)
        defer { try? output.close() }
        var bytes = 0
        while let chunk = try input.read(upToCount: min(256 * 1024, remaining - bytes + 1)), !chunk.isEmpty {
            try Task.checkCancellation()
            guard chunk.count <= remaining - bytes else { throw Failure.tooLarge }
            try output.write(contentsOf: chunk)
            bytes += chunk.count
        }
        return bytes
    }

    static func validName(_ name: String) -> Bool {
        !name.isEmpty && name != "." && name != ".." && name.utf8.count <= 255 &&
            name.rangeOfCharacter(from: .controlCharacters.union(CharacterSet(charactersIn: "/\\"))) == nil
    }

    private func physicalPath(_ url: URL) throws -> String {
        guard let path = realpath(url.path, nil) else { throw Failure.unreadable }
        defer { free(path) }
        return String(cString: path)
    }

    private static func valid(_ item: Item) -> Bool {
        !item.damaged && (!item.text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty || !item.names.isEmpty) && item.text.utf8.count <= maxText &&
            item.names.count <= maxFiles && item.names.allSatisfy(validName)
    }

    private func directories(for owner: Owner, now: Date) throws -> [URL] {
        let entries = try manager.contentsOfDirectory(at: directory(owner.generation), includingPropertiesForKeys: nil)
        return try entries.filter { url in
            let lifetime = manager.fileExists(atPath: url.appending(path: "item").path) ? Self.lifetime : 3600
            guard let created = Int(url.lastPathComponent.prefix(while: \.isNumber)),
                  created > Int(now.timeIntervalSince1970) - lifetime
            else {
                try manager.removeItem(at: url)
                return false
            }
            return true
        }
    }

    private func directory(_ generation: UUID) -> URL {
        root.appending(path: generation.uuidString, directoryHint: .isDirectory)
    }

    private func folder(_ item: Item) -> URL {
        directory(item.generation).appending(path: item.directory, directoryHint: .isDirectory)
    }

    private func readOwner() throws -> Owner? {
        do {
            return try JSONDecoder().decode(Owner.self, from: Data(contentsOf: ownerFile))
        } catch CocoaError.fileReadNoSuchFile { return nil }
    }

    private func verify(_ owner: Owner) throws {
        guard let current = try readOwner(), current.generation == owner.generation, current.account == owner.account else { throw Failure.signedOut }
    }

    private func write(_ value: some Encodable, to file: URL) throws {
        try JSONEncoder().encode(value).write(to: file, options: [.atomic, .completeFileProtection])
    }

    private func locked<T>(_ work: () throws -> T) throws -> T {
        try manager.createDirectory(at: root, withIntermediateDirectories: true, attributes: Self.permissions)
        var root = root
        var values = URLResourceValues()
        values.isExcludedFromBackup = true
        try root.setResourceValues(values)
        let descriptor = open(root.appending(path: ".lock").path, O_RDWR | O_CREAT | O_CLOEXEC, 0o600)
        guard descriptor >= 0 else { throw CocoaError(.fileWriteNoPermission) }
        defer { close(descriptor) }
        guard flock(descriptor, LOCK_EX) == 0 else { throw CocoaError(.fileLocking) }
        defer { flock(descriptor, LOCK_UN) }
        return try work()
    }
}
