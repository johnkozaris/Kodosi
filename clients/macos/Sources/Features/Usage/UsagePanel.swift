import KodosiBridge
import KodosiDesign
import SwiftUI

struct UsageMenuRow: View {
    let launcher: LauncherState
    @Binding var open: Bool

    var body: some View {
        let accounts = launcher.installed.flatMap(\.accounts)
        let nearest = UsageLimit.nearest(of: accounts.flatMap { $0.usage?.limits ?? [] })
        let loading = nearest == nil && accounts.contains(where: \.usagePending)
        FlyoutRow(title: Text("Usage"), value: nearest.map { String(localized: "Up to \($0.used)% used") }
            ?? (loading ? String(localized: "Loading") : ""), identifier: "sidebar.usage", open: $open)
        { _ in
            UsageRing(limit: nearest, lineWidth: 1.75, loading: loading).frame(width: 14, height: 14)
        } trailing: {
            EmptyView()
        }
    }
}

struct UsagePanel: View {
    @Environment(\.theme) private var theme
    let launcher: LauncherState
    let start: (AgentInfo, AgentAccount) -> Void

    private static let dial: CGFloat = 26
    private static let column: CGFloat = 44

    static func windows(of usages: [PlanUsage]) -> [UsageLimit] {
        var windows: [UsageLimit] = []
        for limit in usages.flatMap(\.limits) where !windows.contains(where: { $0.id == limit.id }) {
            windows.append(limit)
        }
        return windows.sorted { ($0.minutes ?? .max, $0.scope ?? "") < ($1.minutes ?? .max, $1.scope ?? "") }
    }

    var body: some View {
        let agents = launcher.installed.filter { !$0.plans.isEmpty }
        VStack(alignment: .leading, spacing: 2) {
            if agents.isEmpty {
                Text("No plan limits to show")
                    .appTextStyle(.footnote).foregroundStyle(theme.colors.inkFaint)
                    .padding(.horizontal, 8).frame(height: 30)
            }
            ForEach(agents.enumerated(), id: \.element.id) { index, info in
                if index > 0 {
                    Rectangle().fill(theme.colors.hairline).frame(height: 1).padding(.horizontal, 8).padding(.vertical, 4)
                }
                let windows = Self.windows(of: info.plans.compactMap(\.usage))
                let grouped = !windows.isEmpty && windows.allSatisfy { $0.scope != nil && $0.minutes != nil }
                header(info, windows: grouped ? [] : windows)
                ForEach(info.plans) { account in
                    UsageAccountRow(info: info, account: account, windows: windows, dial: Self.dial, column: Self.column, grouped: grouped) {
                        start(info, account)
                    }
                }
            }
        }
        .padding(6)
        .frame(width: 296)
        .animation(theme.motion.spring, value: agents.map(\.id))
        .accessibilityElement(children: .contain)
        .accessibilityLabel(Text("Usage"))
        .accessibilityIdentifier("sidebar.usage.panel")
    }

    private func header(_ info: AgentInfo, windows: [UsageLimit]) -> some View {
        HStack(spacing: 8) {
            AgentMark(kind: info.kind, size: 15, activity: .awake)
            Text(verbatim: info.kind.label).appTextStyle(.caption).foregroundStyle(theme.colors.inkMuted)
            Spacer(minLength: 8)
            HStack(spacing: 0) {
                ForEach(windows) { limit in
                    VStack(spacing: 0) {
                        if let scope = limit.scope {
                            Text(verbatim: scope)
                        }
                        if limit.minutes != nil || limit.scope == nil {
                            Text(verbatim: limit.period)
                        }
                    }
                    .appTextStyle(.caption).foregroundStyle(theme.colors.inkFaint)
                    .lineLimit(1).minimumScaleFactor(0.8)
                    .frame(width: Self.column)
                    .tip(verbatim: limit.window)
                }
            }
        }
        .padding(.horizontal, 8).frame(minHeight: 24)
        .accessibilityElement(children: .combine)
    }
}

private struct UsageAccountRow: View {
    @Environment(\.theme) private var theme
    let info: AgentInfo
    let account: AgentAccount
    let windows: [UsageLimit]
    let dial: CGFloat
    let column: CGFloat
    let grouped: Bool
    let start: () -> Void
    @State private var hovered = false

    private var usage: PlanUsage? {
        account.usage
    }

    var body: some View {
        let title = account.title(program: info.program)
        let periods = grouped ? windows.filter { limit in windows.first { $0.minutes == limit.minutes } == limit } : []
        Button(action: start) {
            VStack(spacing: 4) {
                HStack(spacing: 9) {
                    AccountMark(
                        initial: String(title.prefix(1)), key: account.signIn, signedIn: true, size: 20,
                        tint: info.kind.tint(account: info.accounts.firstIndex { $0.name == account.name }),
                    )
                    Text(verbatim: title)
                        .font(scaled: 13, weight: .medium).foregroundStyle(theme.colors.ink)
                        .lineLimit(1).truncationMode(.middle)
                    Spacer(minLength: 10)
                    HStack(spacing: 0) {
                        if grouped {
                            ForEach(periods) { limit in
                                Text(verbatim: limit.period).appTextStyle(.caption)
                                    .foregroundStyle(theme.colors.inkFaint).frame(width: column)
                            }
                        } else if windows.isEmpty {
                            UsageDial(limit: nil, size: dial, loading: account.usagePending).frame(width: column)
                        } else {
                            ForEach(windows) { window in
                                gauge(usage?.limits.first { $0.id == window.id })
                            }
                        }
                    }
                }
                if grouped {
                    let scopes = Set(windows.compactMap(\.scope)).sorted()
                    ForEach(scopes, id: \.self) { scope in
                        HStack(spacing: 0) {
                            Text(verbatim: scope).appTextStyle(.footnote)
                                .foregroundStyle(theme.colors.inkMuted)
                                .multilineTextAlignment(.leading).fixedSize(horizontal: false, vertical: true)
                            Spacer(minLength: 8)
                            ForEach(periods) { period in
                                gauge(usage?.limits.first { $0.scope == scope && $0.minutes == period.minutes })
                            }
                        }
                    }
                }
            }
            .opacity(usage?.stale == true ? 0.55 : 1)
            .padding(.horizontal, 8).padding(.vertical, grouped ? 6 : 0)
            .frame(minHeight: windows.isEmpty ? 38 : 50)
            .menuRowFace(lit: hovered)
        }
        .buttonStyle(.plain)
        .onHover { hovered = $0 }
        .tip(verbatim: account.identity ?? title)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(Text(verbatim: ([title, info.kind.label] + (usage?.limits.map(\.spokenWithReset) ?? [])).joined(separator: ", ")))
        .accessibilityHint(Text("Opens the launcher with this account"))
        .accessibilityAddTraits(.isButton)
        .accessibilityAction { start() }
        .accessibilityIdentifier("sidebar.usage.\(info.agent).\(AccessibilityIdentifier.token(account.name))")
    }

    private func gauge(_ limit: UsageLimit?) -> some View {
        VStack(spacing: 2) {
            if usage == nil || limit != nil {
                UsageDial(limit: limit, size: dial, loading: account.usagePending)
            } else {
                Color.clear.frame(width: dial, height: dial)
            }
            UsageReset(limit: limit)
        }
        .frame(width: column)
    }
}
