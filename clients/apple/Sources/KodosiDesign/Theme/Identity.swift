import KodosiBridge
import SwiftUI

enum StableHash {
    static func value(_ text: String) -> UInt64 {
        var hash: UInt64 = 0xCBF2_9CE4_8422_2325
        for byte in text.utf8 {
            hash ^= UInt64(byte)
            hash = hash &* 0x0000_0100_0000_01B3
        }
        return hash
    }

    static func pick<Element>(_ text: String, from values: [Element]) -> Element {
        values[Int(value(text) % UInt64(values.count))]
    }
}

public enum PersonTint {
    private static let palette: [Color] = [
        hex(0x3C8DB5), hex(0x8573D1), hex(0x2F92A3), hex(0xC2659A),
        hex(0xB58428), hex(0xB362B6), hex(0x607FCC),
    ]

    public static func color(for key: String) -> Color {
        StableHash.pick(key, from: palette)
    }
}

public enum AgentKind: String, CaseIterable, Sendable {
    case claude, codex, copilot, cursor, opencode, antigravity, shell

    public init(program: String?) {
        self = program.flatMap { program in
            AgentKind(rawValue: program) ?? Self.allCases.first { $0.isAgent && $0.executable == program }
        } ?? .shell
    }

    public init(agentName: String?, program: String? = nil) {
        if let kind = program.flatMap({ AgentKind(rawValue: $0) }) {
            self = kind
            return
        }
        let name = agentName?.lowercased() ?? ""
        self = AgentKind.allCases.first { $0.isAgent && name.contains($0.rawValue) } ?? .shell
    }

    public var asset: String? {
        switch self {
        case .claude: "ProviderClaude"
        case .codex: "ProviderCodex"
        case .copilot: "ProviderCopilot"
        case .cursor: "ProviderCursor"
        case .opencode: "ProviderOpencode"
        case .antigravity: "ProviderAntigravity"
        case .shell: nil
        }
    }

    public var isAgent: Bool {
        self != .shell
    }

    public var executable: String {
        switch self {
        case .cursor: "cursor-agent"
        case .antigravity: "agy"
        case .claude, .codex, .copilot, .opencode, .shell: rawValue
        }
    }

    public var tint: Color {
        switch self {
        case .claude: hex(0xD97757)
        case .codex: hex(0x5F6B7A)
        case .copilot: hex(0x8660D9)
        case .cursor: hex(0x4E7C8C)
        case .opencode: hex(0x6F6258)
        case .antigravity: hex(0x3D7F5A)
        case .shell: hex(0x54433A)
        }
    }

    public func commandInk(in theme: AppTheme) -> Color {
        theme.isDark ? tint.mix(with: .white, by: 0.35) : tint.mix(with: .black, by: 0.2)
    }

    public func tint(account place: Int?) -> Color {
        guard let place, place > 0 else { return tint }
        return shades[place % shades.count]
    }

    private var shades: [Color] {
        switch self {
        case .claude: [hex(0xD97757), hex(0xC4301C), hex(0xD38A0F), hex(0x6B3420), hex(0xC9456B)]
        case .codex: [hex(0x5F6B7A), hex(0x2E5A8C), hex(0x2F7D74), hex(0x3A3F4A), hex(0x6E5A7E)]
        case .copilot: [hex(0x8660D9), hex(0x4B3BB0), hex(0xB44BC8), hex(0x5A2F6E), hex(0x5B7BE0)]
        case .cursor, .opencode, .antigravity, .shell: [tint]
        }
    }

    public var label: String {
        switch self {
        case .claude: "Claude Code"
        case .codex: "Codex"
        case .copilot: "Copilot CLI"
        case .cursor: "Cursor"
        case .opencode: "OpenCode"
        case .antigravity: "Antigravity CLI"
        case .shell: String(localized: "Shell", bundle: .module)
        }
    }
}

public extension AgentInfo {
    var kind: AgentKind {
        AgentKind(program: agent)
    }
}

enum ProjectTint {
    private static let palette: [Color] = [
        hex(0xD98A5F), hex(0xD9A441), hex(0xC96F7E), hex(0x8C7BD1),
        hex(0x4F9BB0), hex(0xB8743C), hex(0xA86AAE),
    ]

    static func color(for key: String) -> Color {
        StableHash.pick(key, from: palette)
    }
}

/// The light that falls on every mark, from its top left.
extension LinearGradient {
    static func fromTopLeft(_ colors: [Color]) -> LinearGradient {
        LinearGradient(colors: colors, startPoint: .topLeading, endPoint: .bottomTrailing)
    }

    static func lit(_ tint: Color) -> LinearGradient {
        fromTopLeft([tint.mix(with: .white, by: 0.2), tint, tint.mix(with: .black, by: 0.2)])
    }

    static func rim(_ light: Double = 0.4) -> LinearGradient {
        fromTopLeft([.white.opacity(light), .clear, .black.opacity(0.18)])
    }
}
