import KodosiBridge
import KodosiDesign
import SwiftUI

struct ProjectView: View {
    @Environment(AppDependencies.self) private var deps
    @Environment(\.theme) private var theme
    let project: ProjectEntry
    let state: ProjectViewState
    @Bindable var workspace: ProjectWorkspace
    @State private var dragStart: CGFloat?
    @State private var handleHovered = false
    @State private var dropping = false

    private var projectId: String {
        project.id
    }

    var body: some View {
        GeometryReader { geometry in
            let narrow = geometry.size.width < 720
            let width = min(max(workspace.conversationWidth, 300), max(300, min(540, geometry.size.width - 380)))
            VStack(spacing: 0) {
                ProjectHeader(project: project, state: state, workspace: workspace, narrow: narrow) { part in
                    workspace.part = part
                    deps.workbench.keyboard.stopWriting(in: .project)
                    if narrow {
                        workspace.conversationVisible = false
                    }
                }
                ZStack(alignment: .trailing) {
                    if !(narrow && workspace.conversationVisible) {
                        ProjectContentView(projectId: projectId, state: state, workspace: workspace)
                            .overlay {
                                DropSlot(radius: Radius.xl, shown: dropping, label: String(localized: "Share with project \(project.name)"))
                                    .padding(6)
                            }
                            .projectDrop(projectId, deps: deps, targeted: $dropping)
                            .animation(theme.motion.snappy, value: dropping)
                            .padding(.trailing, workspace.conversationVisible ? width + 6 : 0)
                            .transaction(value: workspace.conversationVisible) { $0.animation = nil }
                    }
                    if workspace.conversationVisible {
                        ProjectConversationView(projectId: projectId, project: project, state: state, workspace: workspace)
                            .frame(width: narrow ? nil : width)
                            .overlay(alignment: .leading) {
                                if !narrow {
                                    resizeHandle(maximum: geometry.size.width - 380)
                                }
                            }
                            .padding([.trailing, .bottom], 6)
                            .transition(theme.motion.reduced ? .opacity : .scale(scale: 0.96, anchor: .topTrailing).combined(with: .opacity))
                    }
                }
            }
        }
        .animation(theme.motion.soft, value: workspace.conversationVisible)
    }

    private func resizeHandle(maximum: CGFloat) -> some View {
        Capsule().fill(theme.colors.inkFaint.opacity(handleHovered || dragStart != nil ? 0.7 : 0))
            .frame(width: 3, height: 34)
            .frame(width: 12).frame(maxHeight: .infinity)
            .contentShape(Rectangle())
            .offset(x: -9)
            .pointerStyle(.columnResize)
            .onHover { handleHovered = $0 }
            .animation(theme.motion.hover, value: handleHovered)
            .gesture(DragGesture(minimumDistance: 1, coordinateSpace: .global).onChanged { value in
                let start = dragStart ?? workspace.conversationWidth
                dragStart = start
                workspace.conversationWidth = min(max(start - value.translation.width, 300), max(300, min(540, maximum)))
            }.onEnded { _ in dragStart = nil })
            .accessibilityHidden(true)
    }
}

/// The part of the project that stands beside the conversation.
private struct ProjectContentView: View {
    @Environment(ProjectStore.self) private var projects
    let projectId: String
    let state: ProjectViewState
    let workspace: ProjectWorkspace

    var body: some View {
        Group {
            if workspace.part == .sessions {
                ProjectSessions(projectId: projectId, workspace: workspace)
            } else if projects.snapshots[projectId] == nil {
                if let failure = state.readFailure {
                    if !workspace.conversationVisible {
                        ProjectRecovery(message: failure) { Task { await projects.read(projectId) } }
                    }
                } else {
                    ProjectSkeleton()
                }
            } else if workspace.part == .tasks {
                ProjectTasksView(projectId: projectId, state: state, workspace: workspace)
            } else {
                ProjectRepositoriesView(projectId: projectId, state: state, workspace: workspace)
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .id(workspace.part)
    }
}
