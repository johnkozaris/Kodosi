import KodosiBridge
import Observation

@Observable
final class ProjectScreenState {
    var part = ProjectPart.conversation
    /// What stands beside the conversation on a wide screen.
    var beside = ProjectPart.sessions
    var showsInfo = false
}
