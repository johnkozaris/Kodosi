import CoreGraphics
import Foundation

public struct ChatDraftPicture: Identifiable, Equatable, Sendable {
    public let id = UUID()
    public let data: Data
    public let thumbnail: CGImage?

    private static let thumbnailPixels = 144

    public static func == (left: Self, right: Self) -> Bool {
        left.id == right.id
    }

    @concurrent
    public static func ready(_ data: Data?) async -> ChatDraftPicture? {
        guard let data, let ready = await AgentPicture.ready(data) else { return nil }
        return await ChatDraftPicture(data: ready, thumbnail: AgentPicture.image(of: ready, filling: thumbnailPixels))
    }
}
