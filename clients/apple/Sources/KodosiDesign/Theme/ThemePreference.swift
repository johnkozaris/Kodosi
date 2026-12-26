import SwiftUI

public enum ThemePreference: String, Sendable {
    case system
    case dark
    case light

    public static let storageKey = "themePreference"
    public static let defaultValue = ThemePreference.dark

    public static var options: [SegmentOption<Self>] {
        [
            SegmentOption(value: .system, title: String(localized: "Auto", bundle: .module)),
            SegmentOption(value: .light, title: String(localized: "Light", bundle: .module), symbol: .sun),
            SegmentOption(value: .dark, title: String(localized: "Dark", bundle: .module), symbol: .moon),
        ]
    }

    public func resolve(systemColorScheme: ColorScheme) -> AppTheme {
        switch self {
        case .system: systemColorScheme == .dark ? .dark : .light
        case .dark: .dark
        case .light: .light
        }
    }

    public var preferredColorScheme: ColorScheme? {
        switch self {
        case .system: nil
        case .dark: .dark
        case .light: .light
        }
    }
}

public enum AppFont: String, CaseIterable, Sendable {
    case system
    case kodosi

    public static let storageKey = "appFont"

    public static var options: [SegmentOption<String>] {
        [
            SegmentOption(value: system.rawValue, title: String(localized: "System", bundle: .module)),
            SegmentOption(value: kodosi.rawValue, title: "Kodosi"),
        ]
    }
}

public enum MotionPreference {
    public static let storageKey = "reducesMotion"
}

#if os(macOS)
    public enum TextSize: String, CaseIterable, Sendable {
        case small, normal, large, larger

        public static let storageKey = "textSize"

        public var scale: CGFloat {
            switch self {
            case .small: 0.92
            case .normal: 1
            case .large: 1.08
            case .larger: 1.16
            }
        }
    }
#endif

public enum SummaryFirst {
    public static let storageKey = "summaryFirst"
}
