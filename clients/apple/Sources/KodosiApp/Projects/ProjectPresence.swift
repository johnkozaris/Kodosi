import KodosiBridge
import KodosiDesign
import SwiftUI

public extension View {
    func showsProject(_ projectId: String, in projects: ProjectStore) -> some View {
        task(id: projectId) { await projects.read(projectId) }
    }

    func showsProjectPart(_ part: ProjectPart, of state: ProjectViewState) -> some View {
        onAppear { state.show(part) }
            .onDisappear { state.hide(part) }
    }
}
