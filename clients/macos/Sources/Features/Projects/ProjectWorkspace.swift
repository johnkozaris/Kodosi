import CoreGraphics
import KodosiBridge
import Observation

@Observable
final class ProjectWorkspace {
    var shownSection = 0
    var conversationVisible = true
    var conversationWidth: CGFloat = 380
    var peopleVisible = false
    var optionsVisible = false
    var renaming = false
    var selectedTerminal: String?
    var showsCanvas = false
    var canvasWide = false
    var canvasWidth: CGFloat?
    var task = ProjectTaskDraft()
    var selectedRepository: String?
    var expandedTask: String?
    var showsRepositoryPicker = false
    var showsIssuePicker = false
    var busy = false
}
