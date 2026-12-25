import CoreGraphics
import KodosiBridge
import Observation

@Observable
final class ProjectWorkspace {
    /// What stands beside the conversation.
    var part = ProjectPart.sessions
    var conversationVisible = true
    var conversationWidth: CGFloat = 380
    var peopleVisible = false
    var selectedTerminal: String?
    var showsCanvas = false
    var canvasArrangement = CanvasArrangement()
    var task = ProjectTaskDraft()
    var selectedRepository: String?
    var busy = false
}
