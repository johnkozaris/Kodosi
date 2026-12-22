import SwiftUI

struct TrailHeader<Label: View>: View {
    @Environment(\.theme) private var theme
    @Binding var open: Bool
    let failed: Int
    let duration: String?
    let hold: () -> Void
    @ContentBuilder let label: Label

    var body: some View {
        let hint = open ? Text("Hide the steps", bundle: .module) : Text("Show the steps", bundle: .module)
        Button {
            hold()
            open.toggle()
        } label: {
            HStack(spacing: 6) {
                Image(icon: .disclosure).font(mac: 8, ios: .caption2, weight: .bold)
                    .rotationEffect(.degrees(open ? 90 : 0)).foregroundStyle(theme.colors.inkFaint)
                label
                if failed > 0 {
                    Circle().fill(theme.colors.caution).frame(width: 6, height: 6).accessibilityHidden(true)
                    Text("\(failed) failed", bundle: .module)
                        .appTextStyle(.footnote).foregroundStyle(theme.colors.caution).fixedSize()
                }
                if let duration {
                    Text(verbatim: duration)
                        .appTextStyle(.footnote).foregroundStyle(theme.colors.inkFaint).fixedSize()
                }
                Spacer(minLength: 0)
            }
            .controlHeight(26).touchTarget(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityValue(open ? Text("Expanded", bundle: .module) : Text("Collapsed", bundle: .module))
        .help(hint)
        .accessibilityHint(hint)
    }
}

struct TrailSummary: View {
    let steps: Int
    let decisions: Int
    var hasThought = false

    var body: some View {
        Text(verbatim: title).appTextStyle(.footnote).lineLimit(1)
    }

    private var title: String {
        if steps == 0, decisions == 0, hasThought {
            return String(localized: "Thought", bundle: .module)
        }
        if steps == 0, decisions > 0 {
            return String(localized: "\(decisions) decisions", bundle: .module)
        }
        let stepsWords = String(localized: "\(steps) steps", bundle: .module)
        guard decisions > 0 else { return stepsWords }
        let decWords = String(localized: "\(decisions) decisions", bundle: .module)
        return "\(stepsWords), \(decWords)"
    }
}

struct AllStepsButton: View {
    @Environment(\.theme) private var theme
    @Binding var open: Bool
    let count: Int
    let hold: () -> Void

    var body: some View {
        if count > 0 {
            Button {
                hold()
                open.toggle()
            } label: {
                HStack(spacing: 4) {
                    Text(open ? String(localized: "Hide steps", bundle: .module)
                        : String(localized: "All \(count) steps", bundle: .module))
                        .appTextStyle(.caption)
                    Image(icon: .disclosure).font(mac: 7.5, ios: .caption2, weight: .bold)
                        .rotationEffect(.degrees(open ? 90 : 0))
                }
                .foregroundStyle(theme.colors.inkFaint)
                .padding(.horizontal, 8).controlHeight(26).touchTarget(Rectangle())
            }
            .buttonStyle(.plain)
        }
    }
}

struct StepRail<Content: View>: View {
    @Environment(\.theme) private var theme
    @ContentBuilder let content: Content

    var body: some View {
        VStack(alignment: .leading, spacing: 2) { content }
            .padding(.leading, 15)
            .background(alignment: .leading) {
                Rectangle().fill(theme.colors.hairline).frame(width: 1)
                    .padding(.leading, 10)
                    .padding(.vertical, 14)
            }
            .padding(.bottom, 4)
            .transition(.opacity)
    }
}

extension View {
    func stepLineTarget() -> some View {
        #if os(iOS)
            let minimum: CGFloat = 38
        #else
            let minimum: CGFloat = 28
        #endif
        return frame(minHeight: minimum).contentShape(Rectangle())
    }
}

struct TrailChip<Label: View>: View {
    @Environment(\.theme) private var theme
    let active: Bool
    var caution = false
    let action: () -> Void
    @ContentBuilder let label: () -> Label

    var body: some View {
        Button(action: action) {
            HStack(spacing: 5) {
                label()
            }
            .appTextStyle(.caption)
            .foregroundStyle(caution ? theme.colors.caution : active ? theme.colors.ink : theme.colors.inkMuted)
            .padding(.horizontal, 10)
            .controlHeight(26)
            .raisedCapsule(fill: active ? theme.colors.lifted : theme.colors.raised)
            .touchTarget(Capsule())
        }
        .buttonStyle(.plain)
    }
}

struct RailBadge<Content: View>: View {
    @Environment(\.theme) private var theme
    var halo: Color?
    @ContentBuilder let content: () -> Content

    var body: some View {
        content()
            .frame(width: 20, height: 20)
            .padding(2)
            .background(halo ?? theme.colors.chat, in: RoundedRectangle(cornerRadius: Radius.xs + 2, style: .continuous))
            .padding(.leading, -17)
    }
}

struct RailIconBadge: View {
    @Environment(\.theme) private var theme
    let symbol: KodosiIcon
    var sign: StatusSign.Form?
    var halo: Color?

    var body: some View {
        RailBadge(halo: halo) {
            Group {
                if let sign {
                    StatusSign(form: sign, size: 10)
                } else {
                    Image(icon: symbol).font(mac: 9.5, ios: .caption2, weight: .semibold)
                        .foregroundStyle(theme.colors.inkMuted).accessibilityHidden(true)
                }
            }
            .frame(width: 20, height: 20)
            .raised(Radius.xs, fill: theme.colors.raised)
        }
    }
}
