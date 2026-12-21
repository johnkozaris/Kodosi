import KodosiBridge
import SwiftUI

public struct DosiCanvasEmpty: View {
    @Environment(\.theme) private var theme
    private let canvas: RuntimeSession

    public init(canvas: RuntimeSession) {
        self.canvas = canvas
    }

    public var body: some View {
        VStack(spacing: 10) {
            DosiFace(mood: canvas.isConnected ? .resting : .off, size: 44, still: true)
            Group {
                if canvas.isConnected {
                    Text("The canvas shows nothing.", bundle: .module)
                } else {
                    Text(verbatim: canvas.statusLabel)
                }
            }
            .appTextStyle(.callout).foregroundStyle(theme.colors.inkMuted)
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }
}

public struct SessionCanvasEmpty<Actions: View>: View {
    @Environment(\.theme) private var theme
    private let files: Bool
    private let actions: Actions

    public init(files: Bool = false, @ContentBuilder actions: () -> Actions) {
        self.files = files
        self.actions = actions()
    }

    public var body: some View {
        VStack(spacing: 14) {
            Image(icon: files ? CanvasSection.files.symbol : .canvas)
                .font(.system(size: 30, weight: .light))
                .foregroundStyle(theme.colors.inkFaint)
            Group {
                if files {
                    Text("No files yet", bundle: .module)
                } else {
                    Text("The canvas shows nothing.", bundle: .module)
                }
            }
            .appTextStyle(.callout).foregroundStyle(theme.colors.inkMuted)
            actions
        }
        .padding(24)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }
}
