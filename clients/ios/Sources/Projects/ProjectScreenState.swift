import Observation

enum ProjectSection: Int, Hashable {
    case conversation
    case tasks
    case sessions
}

@Observable
final class ProjectScreenState {
    var section: ProjectSection = .conversation
    var shownSection: ProjectSection = .sessions
    var showsInfo = false
}
