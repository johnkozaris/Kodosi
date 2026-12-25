import KodosiBridge
import SwiftUI

/// A file that Dosi put on the canvas, with the steps that made it.
struct DosiCanvasResult: View {
    @Environment(DosiPlace.self) private var place
    @Environment(\.theme) private var theme
    @Environment(\.findTarget) private var findTarget
    let item: DosiItem
    let name: String
    let steps: [DosiItem]
    let hold: () -> Void
    @RowState("open") private var open = false

    private var hasDetails: Bool {
        steps.contains { step in
            if case let .tool(tool) = step.body {
                return tool.output != nil
            }
            return false
        }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 3) {
            HStack(spacing: 12) {
                Button { place.open(item) } label: { CanvasFileTitle(name: name, available: true) }
                    .buttonStyle(.plain)
                    .accessibilityLabel(Text("Open \(name) on canvas", bundle: .module)).accessibilityIdentifier("dosi.canvas.file")
                if hasDetails {
                    Button { hold(); open.toggle() } label: {
                        Text(open ? "Hide" : "Details", bundle: .module)
                            .appTextStyle(.caption).foregroundStyle(theme.colors.inkFaint)
                            .padding(.horizontal, 6).controlHeight(24).touchTarget(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .accessibilityLabel(open ? Text("Hide the steps", bundle: .module) : Text("Show the steps", bundle: .module))
                }
            }
            .foregroundStyle(theme.colors.inkMuted)
            if open {
                VStack(alignment: .leading, spacing: 4) {
                    ForEach(steps) { step in
                        if case let .tool(tool) = step.body, let output = tool.output {
                            CodeTile(text: "", output: output)
                        }
                    }
                }
            }
        }
        .onChange(of: findTarget, initial: true) {
            _, id in if steps.contains(where: { $0.id == id }) {
                open = true
            }
        }
    }
}
