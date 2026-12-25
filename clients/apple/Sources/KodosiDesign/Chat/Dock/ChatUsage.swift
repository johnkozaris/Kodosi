import KodosiBridge
import SwiftUI

struct ChatUsage: View {
    @Environment(\.theme) private var theme
    let facts: ChatFacts

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            if let context = facts.context {
                let percent = context.used
                line {
                    UsageRing(used: percent, level: context.level, lineWidth: 2.5).frame(width: 20, height: 20)
                } title: {
                    Text("Context: \(percent)% used", bundle: .module)
                } detail: {
                    Text("\(Self.count(context.tokens)) of \(Self.count(context.window)) tokens", bundle: .module)
                }
            }
            ForEach(facts.limits) { limit in
                line {
                    UsageDial(limit: limit, size: 22)
                } title: {
                    Text(verbatim: limit.spoken)
                } detail: {
                    if let left = ResetTime.left(limit) {
                        Text("Resets in \(ResetTime.spoken(left))", bundle: .module)
                    }
                }
            }
            if let credits = facts.credits {
                line {
                    if let share = credits.share {
                        UsageRing(used: share, level: credits.level, lineWidth: 2.5).frame(width: 20, height: 20)
                    } else {
                        Image(icon: .cost).font(scaled: 18, weight: .regular)
                            .foregroundStyle(theme.colors.inkMuted).frame(width: 22)
                    }
                } title: {
                    Text("AI credits: \(ChatWords.credits(credits.used))", bundle: .module)
                } detail: {
                    if let limit = credits.limit {
                        Text("Limit for this conversation: \(ChatWords.credits(limit))", bundle: .module)
                    } else {
                        Text("This conversation", bundle: .module)
                    }
                }
            }
            if let cost = facts.cost, cost > 0 {
                line {
                    Image(icon: .cost).font(scaled: 18, weight: .regular)
                        .foregroundStyle(theme.colors.inkMuted).frame(width: 22)
                } title: {
                    Text("This conversation", bundle: .module)
                } detail: {
                    Text(verbatim: ChatWords.cost(cost)).monospacedDigit()
                }
            }
        }
        .padding(14)
        .frame(minWidth: 240, alignment: .leading)
        .accessibilityElement(children: .combine)
        .accessibilityIdentifier("chat.usage")
    }

    private func line(
        @ContentBuilder sign: () -> some View, @ContentBuilder title: () -> some View, @ContentBuilder detail: () -> some View,
    ) -> some View {
        HStack(alignment: .center, spacing: 10) {
            sign().accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 2) {
                title().appTextStyle(.footnote).foregroundStyle(theme.colors.ink)
                detail().appTextStyle(.caption).foregroundStyle(theme.colors.inkMuted)
            }
        }
    }

    private static func count(_ tokens: UInt64) -> String {
        Int(clamping: tokens).formatted(.number.notation(.compactName))
    }
}
