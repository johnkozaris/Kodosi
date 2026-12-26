import KodosiBridge
import SwiftUI

/// How much the keys of the message bar say. A bar without room gives words up in this order: the mode's
/// name, the words of the usage readings, a long model name, the numbers.
enum ChatFactsForm: Int, Comparable {
    case whole
    case modeIcon
    case short
    case tight
    case least

    static func < (lhs: Self, rhs: Self) -> Bool {
        lhs.rawValue < rhs.rawValue
    }
}

extension ChatFacts {
    var hasUsage: Bool {
        context != nil || !limits.isEmpty || (cost ?? 0) > 0 || credits != nil
    }
}

/// The keys between the plus and the mic: the model with its mode, the usage readings and the
/// settings. They share one row, and say less as it narrows.
struct ChatFactKeys<ModelKey: View>: View {
    @Environment(\.theme) private var theme
    let facts: ChatFacts
    let modelKey: (_ facts: ChatFacts, _ open: Binding<Bool>) -> ModelKey
    @Binding var modelOpen: Bool
    @Binding var usageOpen: Bool
    let settings: SessionChat?
    @Binding var settingsOpen: Bool

    var body: some View {
        ViewThatFits(in: .horizontal) {
            keys(.whole).fixedSize()
            #if os(macOS)
                keys(.modeIcon).fixedSize()
            #endif
            keys(.short).fixedSize()
            keys(.tight).fixedSize()
            keys(.least)
        }
        .lineLimit(1)
        .monospacedDigit()
        #if os(iOS)
            .factSheet(Text("Usage", bundle: .module), isPresented: $usageOpen, detents: [.medium], identifier: "chat.usage") {
                ChatUsage(facts: facts).padding(20)
            }
            .factSheet(Text("Settings", bundle: .module), isPresented: $settingsOpen, detents: [.medium, .large], identifier: "chat.settings") {
                if let settings {
                    ChatSettings(chat: settings)
                }
            }
        #endif
    }

    private func keys(_ form: ChatFactsForm) -> some View {
        HStack(spacing: 0) {
            model(form)
            if facts.hasUsage {
                ChatUsageKey(facts: facts, open: $usageOpen, form: form).fixedSize().layoutPriority(1)
            }
            if let settings {
                ChatSettingsKey(chat: settings, open: $settingsOpen).fixedSize().layoutPriority(1)
            }
            if facts.background > 0 {
                background.fixedSize().layoutPriority(1)
            }
        }
    }

    @ContentBuilder private func model(_ form: ChatFactsForm) -> some View {
        if facts.model != nil {
            modelKey(facts, $modelOpen)
                .environment(\.chatMode, facts.mode)
                .environment(\.chatFactsForm, form)
                .environment(\.chatModelOpen, modelOpen)
        } else if let mode = facts.mode {
            ChatModeLabel(mode: mode, named: form == .whole)
                .appTextStyle(.footnote).fontWeight(.medium)
                .foregroundStyle(theme.colors.inkMuted)
                .factKey()
        }
    }

    private var background: some View {
        Label { Text(verbatim: "\(facts.background)") } icon: { Image(icon: .sync) }
            .labelStyle(.titleAndIcon)
            .appTextStyle(.footnote).fontWeight(.medium)
            .foregroundStyle(theme.colors.inkMuted)
            .factKey()
            .tip(Text("\(facts.background) commands run in the background", bundle: .module))
            .accessibilityElement(children: .ignore)
            .accessibilityLabel(Text("\(facts.background) commands run in the background", bundle: .module))
    }
}

struct ChatModeLabel: View {
    let mode: ChatMode
    var named = true

    var body: some View {
        HStack(spacing: 4) {
            Image(icon: Self.symbol(mode)).font(mac: 11, ios: .footnote, weight: .semibold)
            if named {
                Text(verbatim: ChatWords.mode(mode))
            }
        }
        .help(Text(verbatim: ChatWords.mode(mode)))
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(Text(verbatim: ChatWords.mode(mode)))
    }

    static func symbol(_ mode: ChatMode) -> KodosiIcon {
        switch mode {
        case .ask: AgentPermissions.ask.symbol
        case .auto: AgentPermissions.auto.symbol
        case .unrestricted: AgentPermissions.unrestricted.symbol
        case .edits: .edit
        case .plan: ChatToolKind.plan.symbol
        case .rules: .lock
        }
    }
}

extension EnvironmentValues {
    @Entry var chatMode: ChatMode?
    @Entry var chatFactsForm = ChatFactsForm.whole
    @Entry var chatModelOpen = false
}

private struct ChatUsageKey: View {
    @Environment(\.theme) private var theme
    let facts: ChatFacts
    @Binding var open: Bool
    let form: ChatFactsForm

    #if os(iOS)
        private static let ring: CGFloat = 14
    #else
        private static let ring: CGFloat = 12
    #endif

    private var credits: String? {
        guard facts.context == nil, facts.limits.isEmpty, (facts.cost ?? 0) <= 0, let used = facts.credits?.used else { return nil }
        return String(localized: "AI credits: \(ChatWords.credits(used))", bundle: .module)
    }

    private var singleRing: (used: Int, level: UsageLevel)? {
        let limit = UsageLimit.nearest(of: facts.limits)
        switch (facts.context, limit) {
        case let (ctx?, lim?):
            let rank: (UsageLevel) -> Int = { $0 == .reached ? 2 : $0 == .near ? 1 : 0 }
            if rank(lim.level) > rank(ctx.level) || (rank(lim.level) == rank(ctx.level) && lim.used > ctx.used) {
                return (lim.used, lim.level)
            }
            return (ctx.used, ctx.level)
        case let (ctx?, nil):
            return (ctx.used, ctx.level)
        case let (nil, lim?):
            return (lim.used, lim.level)
        case (nil, nil):
            return nil
        }
    }

    var body: some View {
        Button { open.toggle() } label: {
            HStack(spacing: form == .least ? 5 : 8) {
                #if os(iOS)
                    if form == .tight || form == .least, let ring = singleRing {
                        UsageRing(used: ring.used, level: ring.level, lineWidth: 2)
                            .frame(width: Self.ring, height: Self.ring)
                    } else {
                        fullMeters
                    }
                #else
                    fullMeters
                #endif
                if facts.context == nil, facts.limits.isEmpty, let cost = facts.cost, cost > 0 {
                    Text(verbatim: ChatWords.cost(cost))
                } else if let credits {
                    Text(verbatim: credits)
                }
            }
            .appTextStyle(.footnote)
            .fontWeight(.medium)
        }
        .buttonStyle(.factKey(open: open))
        #if !os(iOS)
            .kodosiPopover(isPresented: $open, arrowEdge: .top, alignment: .leading) {
                ChatUsage(facts: facts)
            }
        #endif
            .help(Text("Usage", bundle: .module))
            .accessibilityLabel(Text("Usage", bundle: .module))
            .accessibilityValue(Text(verbatim: credits ?? ""))
            .accessibilityIdentifier("chat.usage.key")
    }

    @ContentBuilder private var fullMeters: some View {
        if let context = facts.context {
            let percent = context.used
            meter(used: percent, level: context.level) {
                form <= .modeIcon ? Text("\(percent)% context", bundle: .module) : Text(verbatim: "\(percent)%")
            }
            .animation(theme.motion.snappy, value: percent)
            .accessibilityElement(children: .ignore)
            .accessibilityLabel(Text("Context: \(percent)% used", bundle: .module))
        }
        if let limit = UsageLimit.nearest(of: facts.limits) {
            meter(used: limit.used, level: limit.level) {
                form <= .modeIcon ? Text("\(limit.window) \(limit.used)%", bundle: .module) : Text(verbatim: "\(limit.used)%")
            }
            .accessibilityElement(children: .ignore)
            .accessibilityLabel(Text(verbatim: limit.spoken))
        }
    }

    private func meter(used: Int, level: UsageLevel, words: () -> Text) -> some View {
        HStack(spacing: 4) {
            UsageRing(used: used, level: level, lineWidth: 2).frame(width: Self.ring, height: Self.ring)
            if form != .least {
                words().foregroundStyle(level == .normal ? AnyShapeStyle(.primary) : AnyShapeStyle(level.color(theme.colors)))
            }
        }
    }
}

public struct ChatModelFace: View {
    @Environment(\.theme) private var theme
    @Environment(\.chatMode) private var mode
    @Environment(\.chatFactsForm) private var form
    @Environment(\.chatModelOpen) private var open
    let facts: ChatFacts
    let models: AgentModels?
    let opens: Bool

    public init(facts: ChatFacts, models: AgentModels?, opens: Bool) {
        self.facts = facts
        self.models = models
        self.opens = opens
    }

    public var title: String {
        let listed = models?.models.first { $0.id == facts.model }
        if let listed, !listed.label.isEmpty, listed.label != listed.id { return listed.label }
        return facts.modelName ?? facts.model ?? ""
    }

    public var spoken: String {
        let effort = facts.effort.map { id in
            models?.efforts(for: facts.model).first { $0.id == id }?.label ?? id
        }
        return [title, effort, facts.mode.map(ChatWords.mode)].compactMap(\.self).joined(separator: ", ")
    }

    public var body: some View {
        let levels = models?.efforts(for: facts.model) ?? []
        HStack(spacing: 6) {
            Text(verbatim: title).lineLimit(1).frame(maxWidth: form == .tight ? 96 : nil)
            if let effort = facts.effort {
                if let level = levels.firstIndex(where: { $0.id == effort }) {
                    EffortBars(level: level, count: levels.count, height: 10, width: 2)
                        .help(Text(verbatim: levels[level].label))
                } else if form != .least {
                    Text(verbatim: effort)
                }
            }
            if let mode {
                ChatModeLabel(mode: mode, named: form == .whole)
            }
            if opens {
                Image(icon: .chevronDown).font(scaled: 8, weight: .bold)
                    .foregroundStyle(open ? theme.colors.accentStrong : theme.colors.inkFaint)
                    .rotationEffect(.degrees(open ? 180 : 0))
            }
        }
        .appTextStyle(.footnote)
        .fontWeight(.medium)
    }
}

#if os(iOS)
    public extension View {
        func factSheet(
            _ title: Text, isPresented: Binding<Bool>, detents: Set<PresentationDetent>, identifier: String,
            @ContentBuilder content: @escaping () -> some View,
        ) -> some View {
            sheet(isPresented: isPresented) {
                content()
                    .lineLimit(nil)
                    .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
                    .sheetPage(title, detents: detents, leave: .close("\(identifier).done"))
            }
        }
    }
#endif
