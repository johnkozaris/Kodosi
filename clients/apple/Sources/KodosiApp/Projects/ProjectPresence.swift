import KodosiBridge
import KodosiDesign
import SwiftUI

public extension View {
    func showsProject(_ projectId: String, in projects: ProjectStore) -> some View {
        task(id: projectId) { await projects.open(projectId) }
    }
}
