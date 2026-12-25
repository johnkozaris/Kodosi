import KodosiBridge
import SwiftUI

struct ChatSources: View {
    @Environment(\.theme) private var theme
    @Environment(\.findTarget) private var findTarget
    let rowId: String
    let sources: [ChatSource]
    let hold: () -> Void
    @RowState("open") private var open = false

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            Button {
                hold()
                open.toggle()
            } label: {
                HStack(spacing: 5) {
                    Image(icon: .link).font(mac: 10, ios: .caption, weight: .medium)
                    Text("\(sources.count) references", bundle: .module).appTextStyle(.footnote)
                    FoldChevron(open: open)
                }
                .foregroundStyle(theme.colors.inkFaint)
                .controlHeight(24).touchTarget(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityValue(open ? Text("Expanded", bundle: .module) : Text("Collapsed", bundle: .module))
            if open {
                VStack(alignment: .leading, spacing: 2) {
                    ForEach(Array(sources.enumerated()), id: \.offset) { _, source in
                        sourceRow(source)
                    }
                }
                .padding(.leading, 11)
                .overlay(alignment: .leading) {
                    Rectangle().fill(theme.colors.hairline).frame(width: 1).padding(.leading, 4)
                }
                .transition(.opacity)
            }
        }
        .animation(theme.motion.snappy, value: open)
        .onChange(of: findTarget, initial: true) { _, target in
            if target == rowId {
                open = true
            }
        }
    }

    @ContentBuilder
    private func sourceRow(_ source: ChatSource) -> some View {
        let parsed = URL(string: source.url)
        let validWeb = parsed.map { ["https", "http"].contains($0.scheme?.lowercased()) && $0.host() != nil } ?? false
        let host = parsed?.host()?.replacing(/^www\./, with: "") ?? ""
        let label = source.label.isEmpty ? source.url : source.label
        let row = HStack(alignment: .firstTextBaseline, spacing: 8) {
            Text(verbatim: label).appTextStyle(.footnote).foregroundStyle(validWeb ? theme.colors.ink : theme.colors.inkMuted)
                .lineLimit(1).truncationMode(.tail)
            Spacer(minLength: 4)
            if !host.isEmpty {
                Text(verbatim: host).appTextStyle(.monoCaption).foregroundStyle(theme.colors.inkFaint).lineLimit(1)
            }
        }
        .padding(.vertical, 3)
        .touchTarget(Rectangle())
        if validWeb, let url = parsed {
            Link(destination: url) { row }
        } else {
            row
        }
    }
}
