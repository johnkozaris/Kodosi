import KodosiDesign
import SwiftUI

struct SidebarSectionHeader<Trail: View, Accessory: View>: View {
    @Environment(\.theme) private var theme
    @State private var hovered = false
    let title: LocalizedStringKey
    let identifier: String
    var collapsed: Bool?
    let open: (() -> Void)?
    @ContentBuilder let trail: () -> Trail
    @ContentBuilder let accessory: () -> Accessory

    var body: some View {
        HStack(spacing: 4) {
            if let open {
                Button(action: open) { label }
                    .buttonStyle(.plain)
                    .onHover { hovered = $0 }
                    .onDisappear { hovered = false }
                    .animation(theme.motion.hover, value: hovered)
                    .accessibilityAddTraits(.isHeader)
                    .accessibilityValue(collapsed.map { Text($0 ? "Collapsed" : "Expanded") } ?? Text(verbatim: ""))
                    .accessibilityIdentifier(identifier)
            } else {
                label
                    .accessibilityAddTraits(.isHeader)
                    .accessibilityIdentifier(identifier)
            }
            accessory()
        }
    }

    private var label: some View {
        HStack(spacing: 6) {
            Text(title).appTextStyle(.footnote).fontWeight(.semibold)
                .foregroundStyle(open != nil && hovered ? theme.colors.ink : theme.colors.inkMuted)
            if let collapsed {
                FoldTriangle(collapsed: collapsed)
            }
            Spacer(minLength: 4)
            trail()
        }
        .padding(.leading, SidebarIndent.header).frame(height: 26).contentShape(Rectangle())
    }
}

extension SidebarSectionHeader where Trail == EmptyView, Accessory == EmptyView {
    init(title: LocalizedStringKey, identifier: String, open: (() -> Void)? = nil) {
        self.init(title: title, identifier: identifier, open: open, trail: { EmptyView() }, accessory: { EmptyView() })
    }
}
