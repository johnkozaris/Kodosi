import Foundation
import ImageIO
import UIKit
import UniformTypeIdentifiers

/// Reads what another app shares into an item of the inbox.
struct ShareInput {
    private typealias Failure = ShareInbox.Failure

    private static let mostParts = 32

    private let inbox: ShareInbox
    private var item: ShareInbox.Item
    private var words: [String] = []
    private var bytes = 0

    static func read(_ inputs: [Any], into item: ShareInbox.Item, inbox: ShareInbox) async throws -> ShareInbox.Item {
        let shared = inputs.compactMap { $0 as? NSExtensionItem }
        guard !inputs.isEmpty, inputs.count <= mostParts, shared.reduce(0, { $0 + ($1.attachments?.count ?? 0) }) <= mostParts
        else { throw Failure.tooLarge }
        var input = Self(inbox: inbox, item: item)
        for part in shared {
            try input.add(part.attributedTitle?.string)
            try input.add(part.attributedContentText?.string)
            for provider in part.attachments ?? [] {
                try Task.checkCancellation()
                try await input.take(provider)
            }
        }
        guard !input.words.isEmpty || !input.item.names.isEmpty else { throw Failure.unreadable }
        input.item.text = input.words.joined(separator: "\n")
        return input.item
    }

    /// One thing that is shared. The app can offer it as a file, as a link and as plain text at the same time.
    private mutating func take(_ provider: NSItemProvider) async throws {
        let isFile = provider.hasItemConformingToTypeIdentifier(UTType.fileURL.identifier)
        let isLink = !isFile && provider.hasItemConformingToTypeIdentifier(UTType.url.identifier)
        let type = isFile ? nil : provider.pictureType ?? provider.fileType
        var taken = false
        if isFile {
            try await add(fileAt: Self.url(from: provider))
            taken = true
        }
        if isLink {
            let url = try await Self.url(from: provider)
            guard !url.isFileURL else { throw Failure.unreadable }
            try add(url.absoluteString)
            taken = true
        }
        if let type, !isLink || !type.conforms(to: .text) {
            try await keep { try await Self.copy(provider, type: type, into: $0) }
            taken = true
        }
        if !isFile, isLink || type?.conforms(to: .text) != true,
           let plain = provider.registeredContentTypes.first(where: { $0.conforms(to: .plainText) }),
           let supplied = try await Self.suppliedText(from: provider, as: plain)
        {
            switch supplied {
            case let .words(text): try add(text)
            case let .url(url) where url.isFileURL: try await add(fileAt: url)
            case let .url(url): try add(url.absoluteString)
            }
            taken = true
        }
        guard taken else { throw Failure.unreadable }
    }

    private mutating func add(_ text: String?) throws {
        guard let text else { return }
        guard text.utf8.count <= ShareInbox.maxText else { throw Failure.longText }
        guard !text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty, !words.contains(text) else { return }
        guard text.utf8.count + words.reduce(0, { $0 + $1.utf8.count + 1 }) <= ShareInbox.maxText else { throw Failure.longText }
        words.append(text)
    }

    private mutating func add(fileAt url: URL) async throws {
        try await keep { try await Self.copy(outside: url, into: $0) }
    }

    private mutating func keep(_ copy: (Place) async throws -> Kept) async throws {
        guard item.names.count < ShareInbox.maxFiles else { throw Failure.tooLarge }
        let kept = try await copy(Place(inbox: inbox, item: item, remaining: ShareInbox.maxBytes - bytes))
        item.names.append(kept.name)
        bytes += kept.bytes
    }

    private nonisolated struct Kept {
        let name: String
        let bytes: Int
    }

    /// The next free place in the item, and how many bytes still go there.
    private nonisolated struct Place {
        let inbox: ShareInbox
        let item: ShareInbox.Item
        let remaining: Int

        func copy(_ url: URL, name: String) throws -> Kept {
            try Kept(name: name, bytes: inbox.copy(url, name: name, index: item.names.count, into: item, remaining: remaining))
        }

        /// A file of the other app, which lets this one read it for now.
        func copy(outside url: URL, name: String) throws -> Kept {
            let scoped = url.startAccessingSecurityScopedResource()
            defer {
                if scoped {
                    url.stopAccessingSecurityScopedResource()
                }
            }
            return try Kept(name: name, bytes: inbox.copy(url, name: name, index: item.names.count, into: item, remaining: remaining, external: true))
        }

        func store(_ data: Data, name: String) throws -> Kept {
            try Kept(name: name, bytes: inbox.store(data, name: name, index: item.names.count, into: item, remaining: remaining))
        }
    }

    @concurrent
    private static func copy(outside url: URL, into place: Place) async throws -> Kept {
        try place.copy(outside: url, name: url.lastPathComponent)
    }

    private static func copy(_ provider: NSItemProvider, type: UTType, into place: Place) async throws -> Kept {
        let suggested = provider.suggestedName.flatMap { ShareInbox.validName($0) ? $0 : nil }
        let file: Kept? = try await withCheckedThrowingContinuation { answer in
            _ = provider.loadFileRepresentation(for: type) { url, _, error in
                answer.resume(with: Result {
                    guard let url else {
                        if type.conforms(to: .image) {
                            return nil
                        }
                        throw error ?? Failure.unreadable
                    }
                    var actual = type
                    if type.conforms(to: .image) {
                        guard let source = CGImageSourceCreateWithURL(url as CFURL, nil), let id = CGImageSourceGetType(source),
                              let format = UTType(id as String) else { return nil }
                        actual = format
                    }
                    return try place.copy(url, name: Self.filename(suggested ?? url.lastPathComponent, type: actual))
                })
            }
        }
        if let file {
            return file
        }
        // A share host can supply a UIImage rather than an image file; its file representation can be a keyed archive.
        return try await withCheckedThrowingContinuation { answer in
            provider.loadItem(forTypeIdentifier: type.identifier, options: nil) { loaded, error in
                answer.resume(with: Result {
                    if let url = loaded as? URL, url.isFileURL {
                        return try place.copy(outside: url, name: Self.filename(suggested ?? url.lastPathComponent, type: type))
                    }
                    guard let image = loaded as? UIImage else { throw error ?? Failure.unreadable }
                    guard let data = Self.png(of: image) else { throw Failure.unreadable }
                    return try place.store(data, name: Self.filename(suggested ?? "image", type: .png))
                })
            }
        }
    }

    private nonisolated static func png(of image: UIImage) -> Data? {
        let size = CGSize(width: image.size.width * image.scale, height: image.size.height * image.scale)
        let pixels = size.width * size.height
        guard pixels.isFinite, pixels > 0 else { return nil }
        let scale = min(1, sqrt(CGFloat(ShareInbox.maxBytes / 4) / pixels))
        let bounded = scale == 1 ? image : image.preparingThumbnail(of: CGSize(width: size.width * scale, height: size.height * scale))
        return bounded?.pngData()
    }

    private static func url(from provider: NSItemProvider) async throws -> URL {
        try await withCheckedThrowingContinuation { answer in
            _ = provider.loadObject(ofClass: URL.self) { url, error in
                if let url {
                    answer.resume(returning: url)
                } else {
                    answer.resume(throwing: error ?? Failure.unreadable)
                }
            }
        }
    }

    private enum Supplied: Sendable {
        case words(String), url(URL)
    }

    private static func suppliedText(from provider: NSItemProvider, as type: UTType) async throws -> Supplied? {
        try await withCheckedThrowingContinuation { answer in
            provider.loadItem(forTypeIdentifier: type.identifier, options: nil) { item, _ in
                answer.resume(with: Result {
                    if let url = item as? URL {
                        return .url(url)
                    }
                    if let text = item as? String {
                        return .words(text)
                    }
                    if let text = item as? NSAttributedString {
                        return .words(text.string)
                    }
                    guard let data = item as? Data else { return nil }
                    guard data.count <= 2 * ShareInbox.maxText + 2 else { throw Failure.longText }
                    let unicode = type.conforms(to: .utf16PlainText) || type.conforms(to: .utf16ExternalPlainText) ||
                        data.starts(with: [0xFE, 0xFF]) || data.starts(with: [0xFF, 0xFE])
                    return String(data: data, encoding: unicode ? .utf16 : .utf8).map(Supplied.words)
                })
            }
        }
    }

    private nonisolated static func filename(_ name: String, type: UTType) -> String {
        let ext = URL(filePath: name).pathExtension
        if let suffix = type.preferredFilenameExtension, ext.isEmpty || type.conforms(to: .image) && UTType(filenameExtension: ext)?.conforms(to: .image) != true {
            return name + "." + suffix
        }
        return name
    }
}
