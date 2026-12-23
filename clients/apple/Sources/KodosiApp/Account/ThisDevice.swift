import Foundation
#if os(iOS)
    import UIKit
#endif

/// The device that the person holds, in words.
@MainActor
public enum ThisDevice {
    #if os(iOS)
        public static var isPad: Bool {
            UIDevice.current.userInterfaceIdiom == .pad
        }

        public static var name: String {
            isPad ? String(localized: "iPad") : String(localized: "iPhone")
        }

        public static var title: String {
            isPad ? String(localized: "This iPad") : String(localized: "This iPhone")
        }
    #else
        public static let name = String(localized: "Mac")
        public static let title = String(localized: "This Mac")
    #endif
}
