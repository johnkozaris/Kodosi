import KodosiBridge

enum ViewerKeys {
    struct Key {
        let code: String
        let named: String?
    }

    private struct Entry {
        let mac: UInt16
        let usage: Int
        let key: Key

        init(_ mac: UInt16, _ usage: Int, _ code: String, named: String? = nil) {
            self.mac = mac
            self.usage = usage
            key = Key(code: code, named: named)
        }
    }

    static func key(macKeyCode: UInt16) -> Key? {
        byMac[macKeyCode]
    }

    static func key(hidUsage: Int) -> Key? {
        byUsage[hidUsage]
    }

    static func key(code: String) -> Key? {
        byCode[code]
    }

    static func key(character: Character) -> Key? {
        switch character {
        case "a" ... "z", "A" ... "Z": byCode["Key\(character.uppercased())"]
        case "0" ... "9": byCode["Digit\(character)"]
        case " ": byCode["Space"]
        default: nil
        }
    }

    private static let entries: [Entry] = {
        let letters: [UInt16] = [0, 11, 8, 2, 14, 3, 5, 4, 34, 38, 40, 37, 46, 45, 31, 35, 12, 15, 1, 17, 32, 9, 13, 7, 16, 6]
        let digits: [UInt16] = [29, 18, 19, 20, 21, 23, 22, 26, 28, 25]
        let functions: [UInt16] = [122, 120, 99, 118, 96, 97, 98, 100, 101, 109, 103, 111]
        let keypad: [UInt16] = [82, 83, 84, 85, 86, 87, 88, 89, 91, 92]
        var entries = letters.enumerated().map { index, mac in
            Entry(mac, 0x04 + index, "Key\(Character(UnicodeScalar(65 + index) ?? "A"))")
        }
        entries += digits.enumerated().map { digit, mac in
            Entry(mac, digit == 0 ? 0x27 : 0x1D + digit, "Digit\(digit)")
        }
        entries += functions.enumerated().map { index, mac in
            Entry(mac, 0x3A + index, "F\(index + 1)", named: "F\(index + 1)")
        }
        entries += keypad.enumerated().map { digit, mac in
            Entry(mac, digit == 0 ? 0x62 : 0x58 + digit, "Numpad\(digit)")
        }
        entries += [
            Entry(27, 0x2D, "Minus"), Entry(24, 0x2E, "Equal"),
            Entry(33, 0x2F, "BracketLeft"), Entry(30, 0x30, "BracketRight"),
            Entry(42, 0x31, "Backslash"), Entry(41, 0x33, "Semicolon"),
            Entry(39, 0x34, "Quote"), Entry(50, 0x35, "Backquote"),
            Entry(43, 0x36, "Comma"), Entry(47, 0x37, "Period"), Entry(44, 0x38, "Slash"),
            Entry(36, 0x28, "Enter", named: "Enter"), Entry(76, 0x58, "NumpadEnter", named: "Enter"),
            Entry(53, 0x29, "Escape", named: "Escape"), Entry(51, 0x2A, "Backspace", named: "Backspace"),
            Entry(48, 0x2B, "Tab", named: "Tab"), Entry(49, 0x2C, "Space", named: " "),
            Entry(115, 0x4A, "Home", named: "Home"), Entry(116, 0x4B, "PageUp", named: "PageUp"),
            Entry(117, 0x4C, "Delete", named: "Delete"), Entry(119, 0x4D, "End", named: "End"),
            Entry(121, 0x4E, "PageDown", named: "PageDown"), Entry(124, 0x4F, "ArrowRight", named: "ArrowRight"),
            Entry(123, 0x50, "ArrowLeft", named: "ArrowLeft"), Entry(125, 0x51, "ArrowDown", named: "ArrowDown"),
            Entry(126, 0x52, "ArrowUp", named: "ArrowUp"),
            Entry(65, 0x63, "NumpadDecimal"), Entry(67, 0x55, "NumpadMultiply"),
            Entry(69, 0x57, "NumpadAdd"), Entry(75, 0x54, "NumpadDivide"),
            Entry(78, 0x56, "NumpadSubtract"), Entry(81, 0x67, "NumpadEqual"),
            Entry(71, 0x53, "NumLock", named: "Clear"),
            Entry(56, 0xE1, "ShiftLeft", named: "Shift"), Entry(60, 0xE5, "ShiftRight", named: "Shift"),
            Entry(59, 0xE0, "ControlLeft", named: "Control"),
            Entry(62, 0xE4, "ControlRight", named: "Control"),
            Entry(58, 0xE2, "AltLeft", named: "Alt"), Entry(61, 0xE6, "AltRight", named: "Alt"),
            Entry(55, 0xE3, "MetaLeft", named: "Meta"), Entry(54, 0xE7, "MetaRight", named: "Meta"),
            Entry(57, 0x39, "CapsLock", named: "CapsLock"),
        ]
        return entries
    }()

    private static let byMac = Dictionary(entries.map { ($0.mac, $0.key) }, uniquingKeysWith: { first, _ in first })
    private static let byUsage = Dictionary(entries.map { ($0.usage, $0.key) }, uniquingKeysWith: { first, _ in first })
    private static let byCode = Dictionary(entries.map { ($0.key.code, $0.key) }, uniquingKeysWith: { first, _ in first })
}

extension ViewerInput {
    static func key(_ key: ViewerKeys.Key, typed: String?, down: Bool, modifiers: Modifiers) -> ViewerInput {
        let name = key.named ?? typed ?? ""
        let text = down ? (key.code == "Space" ? " " : key.named == "Enter" ? "\r" : key.named == nil ? typed : nil) : nil
        return .key(down ? .keyDown : .keyUp, key: name, code: key.code, text: text, modifiers: modifiers)
    }
}
