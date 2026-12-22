import KodosiBridge
import KodosiDesign
import SwiftUI

/// Opens the sheet that writes a task, and filters the list below it.
struct ProjectTaskEntry: View {
    @Environment(AppModel.self) private var model
    @Environment(\.theme) private var theme
    let projectId: String
    let repositories: [ProjectRepository]
    @State private var composing = false

    var body: some View {
        HStack(spacing: 10) {
            Button { composing = true } label: {
                HStack(spacing: 10) {
                    Image(icon: .add).font(scaled: 12, weight: .bold)
                    Text("Add a task").appTextStyle(.callout)
                    Spacer(minLength: 0)
                }
                .foregroundStyle(theme.colors.inkFaint)
                .frame(minHeight: 44)
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityIdentifier("project.task.new")
            if !repositories.isEmpty {
                ProjectTaskFilter(state: model.projects.view(projectId), repositories: repositories)
            }
        }
        .padding(.leading, 14).padding(.trailing, 6)
        .raised(Radius.xl)
        .sheet(isPresented: $composing) { ProjectTaskComposer(projectId: projectId) }
    }
}

private struct ProjectTaskComposer: View {
    @Environment(AppModel.self) private var model
    @Environment(\.theme) private var theme
    @Environment(\.dismiss) private var dismiss
    let projectId: String
    @State private var draft = ProjectTaskDraft()
    @State private var busy = false
    @State private var failure: String?
    @State private var added = 0
    @FocusState private var focused: Bool

    var body: some View {
        let linkable = model.projects.snapshots[projectId]?.repositories ?? []
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: 14) {
                    VStack(alignment: .leading, spacing: 10) {
                        HStack(spacing: 10) {
                            Image(icon: .add).font(.system(size: 12, weight: .bold))
                                .foregroundStyle(focused ? theme.colors.accentStrong : theme.colors.inkFaint)
                            TextField("Add a task", text: $draft.title, axis: .vertical)
                                .textFieldStyle(.plain)
                                .tint(theme.colors.accent)
                                .lineLimit(1 ... 3)
                                .appTextStyle(.callout)
                                .focused($focused)
                                .accessibilityIdentifier("project.task.title")
                        }
                        ProjectTaskContext(draft: $draft, repositories: linkable)
                    }
                    .padding(14)
                    .raised(Radius.xl, elevation: focused ? .lifted : .resting)
                    .overlay {
                        RoundedRectangle(cornerRadius: Radius.xl, style: .continuous)
                            .strokeBorder(theme.colors.accent.opacity(focused ? 0.5 : 0), lineWidth: 1.5)
                    }
                    .animation(theme.motion.hover, value: focused)
                    if let failure {
                        ErrorNote(message: failure).transition(AnyTransition.rise)
                    }
                }
                .padding(20)
                .frame(maxWidth: 640)
                .frame(maxWidth: .infinity)
                .animation(theme.motion.spring, value: failure)
            }
            .scrollDismissesKeyboard(.interactively)
            .background(theme.colors.surface)
            .navigationTitle("New task")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Cancel") { dismiss() }
                        .buttonStyle(.kodosi(.ghost, size: .small))
                        .fixedSize()
                        .disabled(busy)
                        .accessibilityIdentifier("project.task.cancel")
                }
                .sharedBackgroundVisibility(.hidden)
                ToolbarItem(placement: .confirmationAction) {
                    Button(action: create) {
                        Text(busy ? "Adding…" : "Add").shimmer(busy)
                    }
                    .buttonStyle(.kodosi(.primary, size: .small))
                    .fixedSize()
                    .disabled(!draft.canCreate || busy)
                    .accessibilityIdentifier("project.task.create")
                }
                .sharedBackgroundVisibility(.hidden)
            }
        }
        .presentationDetents([.medium, .large])
        .kodosiSheet()
        .interactiveDismissDisabled(busy)
        .sensoryFeedback(.success, trigger: added)
        .onAppear { focused = true }
    }

    private func create() {
        let submitted = draft
        guard submitted.canCreate, !busy else { return }
        busy = true
        failure = nil
        let projects = model.projects
        let projectId = projectId
        Task {
            defer { busy = false }
            do {
                try await projects.createTask(submitted, in: projectId)
                added += 1
                if draft == submitted { dismiss() }
            } catch is CancellationError {
                return
            } catch {
                failure = error.localizedDescription
            }
        }
    }
}
