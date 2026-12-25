import KodosiBridge
import KodosiDesign
import SwiftUI

struct DosiKeys: View {
    @Environment(AppDependencies.self) private var deps
    @Environment(\.theme) private var theme
    let sessionId: String
    let item: DosiItem
    let question: DosiQuestion
    @State private var hovered = false

    private var brief: Bool {
        !question.multiple && question.options.count <= 3 && question.options.allSatisfy { $0.count <= 12 }
    }

    var body: some View {
        ViewThatFits(in: .horizontal) {
            if brief {
                HStack(spacing: 4) {
                    face
                    ForEach(question.options, id: \.self) { option in
                        Button(option) { deps.dosi.answer(item, choices: [option]) }
                            .buttonStyle(.kodosi(.secondary, size: .small))
                            .accessibilityIdentifier("dosi.keys.\(AccessibilityIdentifier.token(option)).\(AccessibilityIdentifier.token(sessionId))")
                    }
                }
            }
            HStack(spacing: 4) {
                face
                Button("Answer") { deps.workbench.sidebar.openDosi() }.buttonStyle(.kodosi(.tinted, size: .small))
            }
            Button { deps.workbench.sidebar.openDosi() } label: {
                GhostKeyFace(lit: hovered) { DosiFace(mood: .asking, size: 16) }
            }
            .buttonStyle(PressScaleStyle(scale: 0.9))
            .onHover { hovered = $0 }
            .animation(theme.motion.hover, value: hovered)
            .help(question.question)
            .accessibilityLabel(Text("Answer"))
        }
        .accessibilityElement(children: .contain)
        .accessibilityLabel(Text(question.question))
    }

    private var face: some View {
        DosiFace(mood: .asking, size: 16).help(question.question)
    }
}
