import CoreGraphics
import Foundation
import os

public extension SessionChat {
    func picture(_ picture: ChatPicture, small: Bool, filling pixels: CGSize? = nil) async -> CGImage? {
        guard store != nil, !picture.name.isEmpty else { return nil }
        let key = ChatPictureLoads.Key(session: session, name: picture.name, small: small)
        if let kept = ChatPictureLoads.kept(key), kept.fills(pixels) {
            return kept.image
        }
        for _ in 0 ..< 2 {
            guard let file = await pictureLoads.file(key, fetch: { [weak self] in await self?.fetchFile(key) }) else { return nil }
            if let decoded = await ChatPictureLoads.decode(file, filling: pixels) {
                guard store != nil, !Task.isCancelled else { return nil }
                ChatPictureLoads.keep(decoded, as: key)
                return decoded.image
            }
        }
        return nil
    }

    func keptPicture(_ picture: ChatPicture, small: Bool) -> CGImage? {
        guard store != nil else { return nil }
        return ChatPictureLoads.kept(ChatPictureLoads.Key(session: session, name: picture.name, small: small))?.image
    }

    func pictureFile(_ picture: ChatPicture) async throws -> URL {
        guard let link else { throw RuntimeError.unavailable }
        return try await link.picture(picture.name, small: false)
    }

    private func fetchFile(_ key: ChatPictureLoads.Key) async -> URL? {
        guard let link else { return nil }
        do {
            return try await link.picture(key.name, small: key.small)
        } catch is CancellationError {
            return nil
        } catch {
            Logger.app.debug("A picture of a chat did not come: \(error.localizedDescription, privacy: .public)")
            return nil
        }
    }
}
