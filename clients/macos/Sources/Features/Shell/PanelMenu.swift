import KodosiDesign
import SwiftUI

struct PanelMenuRow<Trailing: View>: View {
    @Environment(\.theme) private var theme
    @Environment(\.closePanel) private var close
    @Environment(\.isEnabled) private var isEnabled
    @State private var hovered = false
    let title: Text
    let icon: KodosiIcon
    let agent: AgentKind?
    let identifier: String
    let destructive: Bool
    let action: () -> Void
    @ContentBuilder let trailing: () -> Trailing

    /// The mark of an `agent` takes the place of the icon.
    init(
        _ title: Text, icon: KodosiIcon, agent: AgentKind? = nil, identifier: String, destructive: Bool = false,
        action: @escaping () -> Void, @ContentBuilder trailing: @escaping () -> Trailing = { EmptyView() },
    ) {
        self.title = title
        self.icon = icon
        self.agent = agent
        self.identifier = identifier
        self.destructive = destructive
        self.action = action
        self.trailing = trailing
    }

    var body: some View {
        let lit = hovered && isEnabled
        Button {
            close()
            action()
        } label: {
            HStack(spacing: 9) {
                Group {
                    if let agent {
                        AgentMark(kind: agent, size: 18, activity: .awake)
                    } else {
                        Image(icon: icon).font(scaled: 12.5, weight: .semibold)
                            .foregroundStyle(lit && !destructive ? theme.colors.ink : ink ?? theme.colors.inkMuted)
                    }
                }
                .frame(width: 18)
                title.font(scaled: 13, weight: .medium).foregroundStyle(ink ?? theme.colors.ink).lineLimit(1)
                Spacer(minLength: 8)
                trailing()
            }
            .padding(.horizontal, 8).frame(height: 30)
            .menuRowFace(lit: lit)
        }
        .buttonStyle(.plain)
        .onHover { hovered = $0 }
        .accessibilityIdentifier(identifier)
    }

    /// The colour of a row that is not an ordinary one.
    private var ink: Color? {
        isEnabled ? destructive ? theme.colors.danger : nil : theme.colors.inkFaint
    }
}

/// A row that opens a panel beside the menu, also when the pointer reaches it.
struct FlyoutRow<Icon: View, Trailing: View>: View {
    @Environment(\.theme) private var theme
    let title: Text
    let value: String
    let identifier: String
    @Binding var open: Bool
    @ContentBuilder let icon: (_ lit: Bool) -> Icon
    @ContentBuilder let trailing: () -> Trailing
    @State private var hovered = false

    var body: some View {
        let lit = hovered || open
        Button { open.toggle() } label: {
            HStack(spacing: 9) {
                icon(lit).frame(width: 18)
                title.font(scaled: 13, weight: .medium).foregroundStyle(theme.colors.ink).lineLimit(1).layoutPriority(1)
                Spacer(minLength: 12)
                trailing()
                Image(icon: .chevronRight).font(scaled: 9, weight: .bold)
                    .foregroundStyle(lit ? theme.colors.inkMuted : theme.colors.inkFaint)
            }
            .padding(.horizontal, 8).frame(height: 30)
            .menuRowFace(lit: lit)
        }
        .buttonStyle(.plain)
        .onHover { inside in
            hovered = inside
            if inside { open = true }
        }
        .accessibilityLabel(title)
        .accessibilityValue(Text(verbatim: value))
        .accessibilityAddTraits(open ? .isSelected : [])
        .accessibilityIdentifier(identifier)
    }
}

extension View {
    func panelMenuWidth(_ width: CGFloat) -> some View {
        frame(minWidth: width, maxWidth: 320).fixedSize(horizontal: true, vertical: false)
    }
}

struct PanelMenuDivider: View {
    @Environment(\.theme) private var theme

    var body: some View {
        Rectangle().fill(theme.colors.hairline).frame(height: 1).padding(.horizontal, 8).padding(.vertical, 3)
    }
}

struct PanelMenuHeader: View {
    @Environment(\.theme) private var theme
    let title: Text

    init(title: LocalizedStringKey) {
        self.title = Text(title)
    }

    init(verbatim: String) {
        title = Text(verbatim: verbatim)
    }

    var body: some View {
        title.appTextStyle(.caption).foregroundStyle(theme.colors.inkFaint)
            .padding(.horizontal, 10).padding(.top, 4).padding(.bottom, 2)
            .frame(maxWidth: .infinity, alignment: .leading)
    }
}
