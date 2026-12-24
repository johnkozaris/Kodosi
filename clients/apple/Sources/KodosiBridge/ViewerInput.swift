public enum ViewerInput: Equatable, Sendable {
    /// Whether a screen or a browser takes a text. The person hears of one that is too long, because the other side
    /// would drop it without a word.
    @MainActor
    static func canPaste(_ text: String, tell commands: CommandSink?) -> Bool {
        guard text.utf8.count <= 1024 * 1024 else {
            commands?.onFailure(ProductInput.pasteTooLarge)
            return false
        }
        return !text.isEmpty && !text.utf8.contains(0)
    }

    public enum MouseEvent: String, Sendable {
        case mousePressed = "press", mouseReleased = "release", mouseMoved = "move", mouseWheel = "wheel"
    }

    public enum MouseButton: String, Sendable { case none, left, middle, right }
    public enum KeyEvent: String, Sendable { case keyDown = "down", keyUp = "up" }

    public struct Modifiers: OptionSet, Sendable {
        public let rawValue: UInt8
        public init(rawValue: UInt8) {
            self.rawValue = rawValue
        }

        public static let alt = Modifiers(rawValue: 1)
        public static let control = Modifiers(rawValue: 2)
        public static let meta = Modifiers(rawValue: 4)
        public static let shift = Modifiers(rawValue: 8)

        fileprivate var json: JSONValue { .uint(UInt64(rawValue)) }
    }

    case mouse(MouseEvent, x: Double, y: Double, button: MouseButton = .none, clicks: Int = 0, deltaX: Double = 0, deltaY: Double = 0,
               modifiers: Modifiers = [])
    case key(KeyEvent, key: String, code: String, text: String? = nil, keyCode: Int = 0, modifiers: Modifiers = [])
    case text(String)

    var isMotion: Bool {
        guard case let .mouse(action, _, _, _, _, _, _, _) = self else { return false }
        return action == .mouseMoved || action == .mouseWheel
    }

    var isRelease: Bool {
        switch self {
        case .mouse(.mouseReleased, _, _, _, _, _, _, _), .key(.keyUp, _, _, _, _, _): true
        default: false
        }
    }

    var isPlainMove: Bool {
        if case .mouse(.mouseMoved, _, _, .none, _, _, _, _) = self {
            return true
        }
        return false
    }

    var json: JSONValue {
        switch self {
        case let .mouse(event, x, y, button, clicks, deltaX, deltaY, modifiers):
            [
                "kind": "mouse", "action": .string(event.rawValue), "x": .double(x), "y": .double(y), "button": .string(button.rawValue),
                "clicks": .int(Int64(clicks)), "deltaX": .double(deltaX), "deltaY": .double(deltaY), "modifiers": modifiers.json,
            ]
        case let .key(event, key, code, text, keyCode, modifiers):
            [
                "kind": "key", "action": .string(event.rawValue), "key": .string(key), "code": .string(code),
                "text": text.map(JSONValue.string), "keyCode": .int(Int64(keyCode)), "modifiers": modifiers.json,
            ]
        case let .text(text): ["kind": "text", "text": .string(text)]
        }
    }
}
