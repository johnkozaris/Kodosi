import CoreText
import Foundation
import GhosttyTerminal
import KodosiKit

public enum TerminalCursorStyle: String, CaseIterable, Codable, Sendable {
    case block, bar, underline
}

public struct TerminalStyle: Sendable {
    /// The empty edge around the text, in points.
    private static let padding = 4

    private let fontFamily: String
    private let fontSize: Float
    private let lineHeight: Double
    private let cursorStyle: TerminalCursorStyle
    private let cursorBlink: Bool
    private let colors: kodosi_terminal_colors_t
    private let scrollbackBytes: UInt

    /// The engine gives the colors and the memory for the lines above the screen.
    public init(
        fontFamily: String, fontSize: Float, lineHeight: Double, cursorStyle: TerminalCursorStyle, cursorBlink: Bool,
        colors: kodosi_terminal_colors_t, scrollbackBytes: UInt,
    ) {
        self.fontFamily = fontFamily
        self.fontSize = fontSize
        self.lineHeight = lineHeight
        self.cursorStyle = cursorStyle
        self.cursorBlink = cursorBlink
        self.colors = colors
        self.scrollbackBytes = scrollbackBytes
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
            padding: (Self.padding, Self.padding),
            cellWidthPixels: cellWidthPixels,
            cellHeightPixels: cellHeightPixels,
        ))
    }

    /// Ghostty's settings for this look, and what every terminal of Kodosi has.
    var configuration: TerminalConfiguration {
        TerminalConfiguration {
            if let family = Self.installedFamily(fontFamily) { $0.set("font-family", family) }
            $0.set("font-size", String(format: "%.2f", Double(fontSize) * 72 / TerminalConfiguration.dotsPerInch))
            $0.set("adjust-cell-height", "\(Int(((lineHeight - 1) * 100).rounded()))%")
            $0.set("cursor-style", cursorStyle.rawValue)
            $0.set("cursor-style-blink", cursorBlink)
            $0.set("window-padding-x", Self.padding)
            $0.set("window-padding-y", Self.padding)
            $0.set("background", Self.digits(colors.background))
            $0.set("foreground", Self.digits(colors.foreground))
            $0.set("cursor-color", Self.digits(colors.cursor))
            $0.set("selection-background", Self.digits(colors.selection_background))
            $0.set("selection-foreground", Self.digits(colors.selection_foreground))
            for (index, color) in withUnsafeBytes(of: colors.ansi, { Array($0.bindMemory(to: UInt32.self)) }).enumerated() {
                $0.set("palette", "\(index)=\(Self.digits(color))")
            }
            $0.set("minimum-contrast", colors.minimum_contrast)
            $0.set("scrollback-limit-bytes", scrollbackBytes)
            $0.set("image-storage-limit", KODOSI_TERMINAL_IMAGE_STORAGE_MAX_BYTES)
            $0.set("clipboard-read", "allow")
            $0.set("clipboard-write", "allow")
            #if os(macOS)
                $0.set("mouse-hide-while-typing", true)
            #endif
        }
    }

    private static func digits(_ color: UInt32) -> String {
        String(format: "%06x", color)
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
