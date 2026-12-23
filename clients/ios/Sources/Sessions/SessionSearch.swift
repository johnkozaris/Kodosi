import Foundation
import KodosiBridge
import KodosiDesign

extension RuntimeSession {
    /// Finds the words in what a row of the list shows.
    func matches(_ query: String) -> Bool {
        let shown = [name, activity, hostLabel, ownerName, projectName, folderName, repositoryName, agent.label]
        return shown.contains { $0?.localizedStandardContains(query) == true }
    }
}
