import KodosiBridge
import SwiftUI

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
