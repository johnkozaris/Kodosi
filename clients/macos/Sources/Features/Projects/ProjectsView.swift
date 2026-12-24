import KodosiBridge
import KodosiDesign
import SwiftUI

struct ProjectsView: View {
    @Environment(AppDependencies.self) private var deps

    var body: some View {
        if let projectId = deps.workbench.selectedProjectId {
            Group {
                if let detail = deps.projects.details[projectId] {
                    ProjectView(detail: detail, state: deps.projects.view(projectId), workspace: deps.workbench.workspace(of: projectId))
                        .id(projectId)
                        .transition(.opacity)
                } else if let failure = deps.projects.detailFailures[projectId] {
                    ProjectRecovery(message: failure) { Task { await deps.projects.open(projectId) } }
                } else {
                    ProjectSkeleton()
                }
            }
            .showsProject(projectId, in: deps.projects)
        }
    }
}

struct NewProjectSheet: View {
    @Environment(AppDependencies.self) private var deps
    @Environment(\.theme) private var theme
    @State private var name = ""
    @State private var making = Attempt()
    @FocusState private var focused: Bool

    /// Something is typed. Whether it can be a name, the engine says.
    private var valid: Bool {
        !name.allSatisfy(\.isWhitespace)
    }

    var body: some View {
        VStack(spacing: 22) {
            ProjectSigil(key: name.isEmpty ? "new" : name, size: 64)
                .animation(theme.motion.spring, value: name)
            VStack(spacing: 6) {
                Text("Name your project").appTextStyle(.title).foregroundStyle(theme.colors.ink)
                Text("Invite friends after. Your sessions in the project go to your friends.")
                    .appTextStyle(.footnote).foregroundStyle(theme.colors.inkMuted).multilineTextAlignment(.center)
            }
            TextField("Launch week", text: $name)
                .textFieldStyle(WellTextFieldStyle(radius: Radius.lg)).focused($focused)
                .onSubmit(create).accessibilityIdentifier("projects.create.name")
            if let error = making.failure {
                ErrorNote(message: error)
            }
            HStack(spacing: 8) {
                Button("Cancel") { deps.workbench.close(.newProject) }.keyboardShortcut(.cancelAction).buttonStyle(.kodosi(.ghost, size: .large))
                Button(action: create) {
                    Text(making.running ? "Making…" : "Make project").frame(maxWidth: .infinity).shimmer(making.running)
                }
                .buttonStyle(.kodosi(.primary, size: .large)).disabled(making.running || !valid)
                .accessibilityIdentifier("projects.create.confirm")
            }
        }
        .padding(28).frame(width: 400)
        .onAppear { focused = true }
    }

    private func create() {
        guard valid else { return }
        making.run {
            let id = try await deps.projects.create(name: name, inviting: [])
            deps.workbench.close(.newProject)
            deps.openProject(id: id)
        }
    }
}
