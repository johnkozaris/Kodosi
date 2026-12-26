import KodosiBridge
import SwiftUI

/// The note that a question is about: one quiet line below the words, which opens what is written there.
struct FromNoteLine: View {
    @Environment(\.theme) private var theme
    let note: FromNote
    let reveal: Bool
    let hold: () -> Void
    @RowState("fromNote") private var open = false

    /// Find leads to the words of the note, because they are folded away.
    nonisolated static func target(in item: String) -> String {
        "\(item).note"
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            if note.text.isEmpty {
                line
            } else {
                Button {
                    hold()
                    open.toggle()
                } label: {
                    line.touchTarget(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityValue(open ? Text("Expanded", bundle: .module) : Text("Collapsed", bundle: .module))
                .accessibilityIdentifier("message.note")
            }
            if open {
                Text(verbatim: note.text).appTextStyle(.footnote).foregroundStyle(theme.colors.inkMuted).messageTextSelection()
                    .padding(.leading, 11)
                    .overlay(alignment: .leading) {
                        Rectangle().fill(theme.colors.hairline).frame(width: 1).padding(.leading, 4)
                    }
                    .transition(.opacity)
            }
        }
        .animation(theme.motion.snappy, value: open)
        .onChange(of: reveal, initial: true) { _, show in
            if show { open = true }
        }
    }

    private var line: some View {
        HStack(spacing: 5) {
            Image(icon: .notes).font(mac: 10, ios: .caption, weight: .medium)
            Text("From the note \(Text(verbatim: note.name).fontWeight(.semibold))", bundle: .module)
                .appTextStyle(.footnote).lineLimit(1)
            if !note.text.isEmpty {
                FoldChevron(open: open)
            }
        }
        .foregroundStyle(theme.colors.inkMuted)
        .controlHeight(24)
    }
}
