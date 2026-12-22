import Foundation
import KodosiBridge

enum ChatWords {
    private static var locale: Locale {
        Locale(identifier: AppLanguage.current)
    }

    @MainActor
    static func now(_ now: ChatNow?, in chat: SessionChat) -> String {
        switch now {
        case .writing: String(localized: "writing", bundle: .module)
        case .waiting: String(localized: "waiting", bundle: .module)
        case .retrying: String(localized: "retrying", bundle: .module)
        case .compacting: String(localized: "compacting", bundle: .module)
        case let .tool(id):
            if let item = chat.item(id), case let .tool(tool) = item.body {
                tool.words
            } else {
                String(localized: "thinking", bundle: .module)
            }
        case .thinking, nil: String(localized: "thinking", bundle: .module)
        }
    }

    static func mode(_ mode: ChatMode) -> String {
        switch mode {
        case .ask: AgentPermissions.ask.label
        case .auto: AgentPermissions.auto.label
        case .unrestricted: AgentPermissions.unrestricted.label
        case .edits: String(localized: "Edits", bundle: .module)
        case .plan: String(localized: "Plan", bundle: .module)
        case .rules: String(localized: "Rules", bundle: .module)
        }
    }

    static func duration(_ ms: UInt64) -> String {
        Duration.milliseconds(Int64(ms)).formatted(.units(allowed: [.hours, .minutes, .seconds], width: .narrow).locale(locale))
    }

    static func cost(_ dollars: Double) -> String {
        dollars.formatted(.currency(code: "USD").precision(.fractionLength(2)).locale(locale))
    }

    static func credits(_ credits: Double) -> String {
        credits.formatted(.number.precision(.fractionLength(0 ... 2)).locale(locale))
    }
}
