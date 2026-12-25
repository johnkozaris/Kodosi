import KodosiDesign
import SwiftUI

struct SheetRow<Leading: View, Trailing: View>: View {
    @Environment(\.theme) private var theme
    @Environment(\.dynamicTypeSize) private var typeSize
    let title: String
    var subtitle: String?
    var monoSubtitle = false
    var titleColor: Color?
    /// A long value makes room for the title.
    var keepsTitle = false
    @ContentBuilder let leading: () -> Leading
    @ContentBuilder let trailing: () -> Trailing

    var body: some View {
        let layout = typeSize.isAccessibilitySize
            ? AnyLayout(VStackLayout(alignment: .leading, spacing: 8))
            : AnyLayout(HStackLayout(spacing: 12))
        HStack(alignment: typeSize.isAccessibilitySize ? .top : .center, spacing: 12) {
            leading().frame(width: 28)
            layout {
                VStack(alignment: .leading, spacing: 2) {
                    Text(title).appTextStyle(.body).foregroundStyle(titleColor ?? theme.colors.ink)
                        .fixedSize(horizontal: keepsTitle && !typeSize.isAccessibilitySize, vertical: false)
                    if let subtitle {
                        Text(subtitle).appTextStyle(monoSubtitle ? .monoCaption : .footnote).foregroundStyle(theme.colors.inkMuted)
                            .lineLimit(typeSize.isAccessibilitySize ? nil : 2).truncationMode(.middle)
                    }
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                trailing().layoutPriority(1)
            }
        }
        .padding(.horizontal, 14).padding(.vertical, 8)
        .frame(maxWidth: .infinity, minHeight: 52, alignment: .leading)
        .contentShape(Rectangle())
    }
}

struct ChoiceAction: Identifiable {
    let id: String
    let title: String
    let disabled: Bool
    let perform: () -> Void
}

struct ChoiceRow<Value: Hashable, Leading: View, Accessory: View>: View {
    @Environment(\.theme) private var theme
    @Environment(\.dynamicTypeSize) private var typeSize
    let title: String
    var subtitle: String?
    let value: String
    var loading = false
    let values: [Value]
    let selection: Value
    let label: (Value) -> String
    let choose: (Value) -> Void
    var actions: [ChoiceAction] = []
    @ContentBuilder let leading: () -> Leading
    @ContentBuilder let accessory: () -> Accessory

    var body: some View {
        if values.count > 1 || !actions.isEmpty {
            Menu {
                Picker(selection: Binding { selection } set: { if $0 != selection { choose($0) } }) {
                    ForEach(values, id: \.self) { value in
                        Text(verbatim: label(value)).tag(value)
                    }
                } label: {
                    Text(verbatim: title)
                }
                ForEach(actions) { action in
                    Button(action.title, action: action.perform).disabled(action.disabled).accessibilityIdentifier(action.id)
                }
            } label: {
                row(chooses: true)
            }
            .menuStyle(.button)
            .buttonStyle(ListRowButtonStyle())
            .accessibilityLabel(Text(verbatim: title))
            .accessibilityValue(Text(verbatim: [value, subtitle].compactMap(\.self).joined(separator: ", ")))
        } else {
            row(chooses: false)
                .accessibilityElement(children: .combine)
        }
    }

    private func row(chooses: Bool) -> some View {
        SheetRow(title: title, subtitle: subtitle, keepsTitle: true, leading: leading) {
            HStack(spacing: 7) {
                accessory()
                Text(verbatim: value).appTextStyle(.body).foregroundStyle(theme.colors.inkMuted)
                    .lineLimit(typeSize.isAccessibilitySize ? nil : 1).truncationMode(.middle).shimmer(loading)
                if chooses {
                    Image(icon: .chevrons).font(.system(size: 10, weight: .semibold))
                        .foregroundStyle(theme.colors.inkFaint)
                }
            }
        }
    }
}

extension ChoiceRow where Accessory == EmptyView {
    init(
        title: String, subtitle: String? = nil, value: String, loading: Bool = false, values: [Value], selection: Value,
        label: @escaping (Value) -> String, choose: @escaping (Value) -> Void, actions: [ChoiceAction] = [],
        @ContentBuilder leading: @escaping () -> Leading,
    ) {
        self.init(
            title: title, subtitle: subtitle, value: value, loading: loading, values: values, selection: selection, label: label,
            choose: choose, actions: actions, leading: leading,
        ) { EmptyView() }
    }
}
