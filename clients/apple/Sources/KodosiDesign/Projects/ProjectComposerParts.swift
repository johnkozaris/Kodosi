import KodosiBridge
import SwiftUI

public struct ProjectPostRecovery: View {
    @Environment(\.theme) private var theme
    let state: ProjectViewState

    public init(state: ProjectViewState) {
        self.state = state
    }

    public var body: some View {
        if let post = state.returnedPost {
            VStack(alignment: .leading, spacing: 4) {
                Text(verbatim: post.text).appTextStyle(.body).foregroundStyle(theme.colors.ink)
                    .lineLimit(2).copiesMessage(post.text)
                HStack(spacing: 6) {
                    Image(icon: .warning).foregroundStyle(theme.colors.caution)
                    Text(verbatim: post.reason).appTextStyle(.footnote).foregroundStyle(theme.colors.inkMuted).lineLimit(3)
                        .frame(maxWidth: .infinity, alignment: .leading)
                    Button {
                        state.message = state.message.isEmpty ? post.text : post.text + "\n" + state.message
                        state.returnedPost = nil
                    } label: { Text("Add to draft", bundle: .module) }
                        .buttonStyle(.kodosi(.tinted, size: .small))
                        .accessibilityIdentifier("project.message.restore")
                    IconButton(title: "Remove", bundle: .module, symbol: .close, identifier: "project.message.remove", size: 22) {
                        state.returnedPost = nil
                    }
                }
            }
            .padding(8)
            .raised(Radius.md, fill: theme.colors.raised)
        }
    }
}
