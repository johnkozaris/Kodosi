import CoreText
import Foundation
import GhosttyTerminal
import KodosiKit

public enum TerminalCursorStyle: String, CaseIterable, Codable, Sendable {
    case block, bar, underline
}

public struct TerminalStyle: Sendable {
    public let fontFamily: String
    public let fontSize: Float
    public let lineHeightAdjustment: Int
    public let cursorStyle: TerminalCursorStyle
    public let cursorBlink: Bool
    public let scrollback: TerminalScrollbackBudget
    public let paddingX: Int
    public let paddingY: Int
    public let minimumContrast: Double
    public let palette: TerminalPalette

    public init(
        fontFamily: String,
        fontSize: Float,
        lineHeightAdjustment: Int,
        cursorStyle: TerminalCursorStyle,
        cursorBlink: Bool,
        scrollback: TerminalScrollbackBudget,
        paddingX: Int,
        paddingY: Int,
        minimumContrast: Double,
        palette: TerminalPalette,
    ) {
        self.fontFamily = fontFamily
        self.fontSize = fontSize
        self.lineHeightAdjustment = lineHeightAdjustment
        self.cursorStyle = cursorStyle
        self.cursorBlink = cursorBlink
        self.scrollback = scrollback
        self.paddingX = paddingX
        self.paddingY = paddingY
        self.minimumContrast = minimumContrast
        self.palette = palette
    }

    public func grid(
        fitting size: CGSize,
        scale: Double,
        cellWidthPixels: UInt32,
        cellHeightPixels: UInt32,
    ) -> TerminalViewport {
        TerminalViewport(TerminalGridMetrics(
            fittingWidth: UInt32((max(0, size.width) * scale).rounded(.down)),
            height: UInt32((max(0, size.height) * scale).rounded(.down)),
            scale: scale,
            padding: (paddingX, paddingY),
            cellWidthPixels: cellWidthPixels,
            cellHeightPixels: cellHeightPixels,
        ))
    }

    /// Ghostty's settings for this look, and what every terminal of Kodosi has.
    var configuration: TerminalConfiguration {
        TerminalConfiguration {
            if let family = Self.installedFamily(fontFamily) { $0.set("font-family", family) }
            $0.set("font-size", String(format: "%.2f", Double(fontSize) * 72 / TerminalConfiguration.dotsPerInch))
            $0.set("adjust-cell-height", "\(lineHeightAdjustment)%")
            $0.set("cursor-style", cursorStyle.rawValue)
            $0.set("cursor-style-blink", cursorBlink)
            $0.set("window-padding-x", paddingX)
            $0.set("window-padding-y", paddingY)
            $0.set("background", palette.background)
            $0.set("foreground", palette.foreground)
            $0.set("cursor-color", palette.cursor)
            $0.set("selection-background", palette.selectionBackground)
            $0.set("selection-foreground", palette.selectionForeground)
            for (index, color) in palette.ansiColors.enumerated() {
                $0.set("palette", "\(index)=\(color)")
            }
            $0.set("minimum-contrast", minimumContrast)
            $0.set("scrollback-limit-bytes", scrollback.bytes)
            $0.set("image-storage-limit", KODOSI_TERMINAL_IMAGE_STORAGE_MAX_BYTES)
            $0.set("clipboard-read", "allow")
            $0.set("clipboard-write", "allow")
            #if os(macOS)
                $0.set("mouse-hide-while-typing", true)
            #endif
        }
    }

    /// The name under which this device has a font. The app carries JetBrains Mono under a name of its own.
    public static func installedFamily(_ family: String) -> String? {
        (family == "JetBrains Mono" ? [family, "Kodosi NF Mono"] : [family]).first { name in
            let descriptor = CTFontDescriptorCreateWithAttributes([kCTFontFamilyNameAttribute: name] as CFDictionary)
            let family = NSSet(object: kCTFontFamilyNameAttribute)
            return CTFontDescriptorCreateMatchingFontDescriptor(descriptor, family) != nil
        }
    }
}
