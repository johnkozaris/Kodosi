import CoreGraphics
import Foundation
import ImageIO
@testable import KodosiBridge
@testable import KodosiDesign
import Testing
import UniformTypeIdentifiers

@Test(arguments: [UTType.heic, .jpeg])
func `a photo is sent without the place where it was taken`(_ type: UTType) throws {
    let photo = try picture(type, [
        kCGImagePropertyOrientation: 6,
        kCGImagePropertyGPSDictionary: [kCGImagePropertyGPSLatitude: 37.33, kCGImagePropertyGPSLatitudeRef: "N"],
    ])
    let source = try #require(CGImageSourceCreateWithData(photo as CFData, nil))
    let sent = try #require(AgentPicture.encoded(source, side: 64, alpha: false))
    let copy = try #require(CGImageSourceCreateWithData(sent as CFData, nil))
    let properties = try #require(CGImageSourceCopyPropertiesAtIndex(copy, 0, nil) as? [CFString: Any])
    #expect(properties[kCGImagePropertyGPSDictionary] == nil)
}

@MainActor
@Test func `Notes ink requires an explicit draft and cannot displace another attachment`() throws {
    let png = try picture(.png)
    let ink = png.base64EncodedString()
    for immediate in [true, nil] {
        #expect(NotesSharePayload(text: "Sketch", immediate: immediate, ink: ink).draftInk == nil)
    }
    let data = try #require(NotesSharePayload(text: "Sketch", immediate: false, ink: ink).draftInk)
    #expect(data == png)
    let draft = DraftAttachments()
    for _ in 0 ..< draft.room {
        try #require(draft.add(ChatDraftPicture(data: data, thumbnail: nil)))
    }
    let kept = draft.pictures
    #expect(!draft.add(ChatDraftPicture(data: data, thumbnail: nil)))
    #expect(draft.pictures == kept)
}

private func picture(_ type: UTType, _ properties: [CFString: Any]? = nil) throws -> Data {
    let context = try #require(CGContext(data: nil, width: 128, height: 64, bitsPerComponent: 8, bytesPerRow: 0,
                                         space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.noneSkipLast.rawValue))
    context.setFillColor(red: 0.9, green: 0.1, blue: 0.1, alpha: 1)
    context.fill(CGRect(x: 0, y: 0, width: 64, height: 64))
    let image = try #require(context.makeImage())
    let data = NSMutableData()
    let destination = try #require(CGImageDestinationCreateWithData(data, type.identifier as CFString, 1, nil))
    CGImageDestinationAddImage(destination, image, properties as CFDictionary?)
    try #require(CGImageDestinationFinalize(destination))
    return data as Data
}
