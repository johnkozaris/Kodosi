import KodosiBridge
import SwiftUI

struct ChatCanvas {
    let canvas: KodosiBridge.Canvas?
    let open: ((CanvasShown) -> Void)?

    func action(for link: String) -> (() -> Void)? {
        guard let open, let shown = canvas?.opened(by: link) else { return nil }
        return { open(shown) }
    }
}

extension EnvironmentValues {
    @Entry var chatCanvas: ChatCanvas?
}

struct ChatCanvasResult: View {
    @Environment(\.chatCanvas) private var canvas
    @Environment(\.theme) private var theme
    let key: String
    let name: String

    var body: some View {
        let item = canvas?.canvas?.items.first { $0.key == key && !$0.missing }
        Group {
            if let item, let open = canvas?.open {
                Button { open(.item(item)) } label: { CanvasFileTitle(name: name, available: true) }
                    .buttonStyle(.plain)
                    .accessibilityLabel(Text("Open \(name) on canvas", bundle: .module))
                    .accessibilityIdentifier("chat.canvas.file")
            } else {
                CanvasFileTitle(name: name, available: false)
            }
        }
        .foregroundStyle(theme.colors.inkMuted)
    }
}
