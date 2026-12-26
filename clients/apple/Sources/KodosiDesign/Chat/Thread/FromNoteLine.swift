import KodosiBridge
import SwiftUI

/// The note that a question is about: one quiet line below the words, which opens what is written there.
struct FromNoteLine: View {
    @Environment(\.theme) private var theme
    @Environment(\.findHit) private var hit
    @Environment(\.rowName) private var row
    let note: FromNote
    let hold: () -> Void
    @RowState("fromNote") private var open = false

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
                MessageText(text: note.text, targets: [])
                    .environment(\.rowName, "\(row).note")
                    .appTextStyle(.footnote).foregroundStyle(theme.colors.inkMuted).messageTextSelection()
                    .padding(.leading, 11)
                    .overlay(alignment: .leading) {
                        Rectangle().fill(theme.colors.hairline).frame(width: 1).padding(.leading, 4)
                    }
                    .transition(.opacity)
            }
        }
        .animation(theme.motion.snappy, value: open)
        .onChange(of: hit, initial: true) { _, hit in
            if let hit, hit.inNote, hit.row == row { open = true }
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
