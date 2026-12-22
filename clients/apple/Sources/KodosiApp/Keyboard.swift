#if os(macOS)
    import Observation
    import SwiftUI

    /// Who has the keyboard: a session, or the box beside the sessions that the person writes in. A session takes it from
    /// the box only when the person picks one, and after a sheet the box gets it back.
    @MainActor
    @Observable
    public final class Keyboard {
        public enum Box {
            case dosi, project
        }

        public private(set) var writing: Box?
        /// False while something covers the sessions.
        public var stageTakesKeys = true

        public init() {}

        public func write(in box: Box) {
            if writing != box {
                writing = box
            }
        }

        public func stopWriting(in box: Box? = nil) {
            if writing != nil, box == nil || writing == box {
                writing = nil
            }
        }
    }

    public extension View {
        /// Tells the keyboard's owner while the person writes in this box. `restore` gives the box the keyboard after a sheet.
        func keepsKeys(_ box: Keyboard.Box, words: @autoclosure @escaping () -> String, focused: Bool,
                       enabled: Bool = true, restore: @escaping () -> Void) -> some View
        {
            modifier(KeepsKeys(box: box, words: words, focused: focused, enabled: enabled, restore: restore))
        }
    }

    private struct KeepsKeys: ViewModifier {
        @Environment(Keyboard.self) private var keyboard
        let box: Keyboard.Box
        let words: () -> String
        let focused: Bool
        let enabled: Bool
        let restore: () -> Void

        func body(content: Content) -> some View {
            content
                .onChange(of: focused) { _, focused in
                    if focused {
                        keyboard.write(in: box)
                    } else if enabled, keyboard.stageTakesKeys {
                        keyboard.stopWriting(in: box)
                    }
                }
                .onChange(of: words()) { _, _ in
                    if focused { keyboard.write(in: box) }
                }
                .onChange(of: keyboard.stageTakesKeys) { _, open in
                    if open, keyboard.writing == box { restore() }
                }
                .onDisappear { keyboard.stopWriting(in: box) }
        }
    }
#endif
