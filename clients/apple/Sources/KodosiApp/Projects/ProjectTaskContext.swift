import KodosiBridge
import KodosiDesign
import SwiftUI

/// What a new task says beside its title, and the repositories that it belongs to.
public struct ProjectTaskContext<More: View>: View {
    @Binding var draft: ProjectTaskDraft
    let repositories: [ProjectRepository]
    let more: More

    public init(draft: Binding<ProjectTaskDraft>, repositories: [ProjectRepository], @ContentBuilder more: () -> More = { EmptyView() }) {
        _draft = draft
        self.repositories = repositories
        self.more = more()
    }

    public var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            TextField("Context for whoever picks it up", text: $draft.description, axis: .vertical)
                .textFieldStyle(.plain).appTextStyle(.body).lineLimit(2 ... 8)
                .accessibilityIdentifier("project.task.description")
            if !repositories.isEmpty {
                FlowLayout(spacing: 6) {
                    ForEach(repositories) { repository in
                        let on = draft.repositoryIds.contains(repository.id)
                        Button {
                            draft.repositoryIds.formSymmetricDifference([repository.id])
                        } label: {
                            Tag(text: repository.name, symbol: on ? .check : .repository, tone: on ? .accent : .neutral).touchTarget()
                        }
                        .buttonStyle(PressScaleStyle())
                        .accessibilityAddTraits(on ? .isSelected : [])
                        .accessibilityIdentifier("project.task.repository.\(AccessibilityIdentifier.token(repository.id))")
                    }
                    more
                }
            }
        }
    }
}
