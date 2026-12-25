import Foundation
import KodosiBridge

public extension ProjectStore {
    func selectionIds(including selected: String?) -> [String?] {
        let ids = entries.map(\.id)
        if let selected, !ids.contains(selected) {
            return [nil, selected] + ids
        }
        return [nil] + ids
    }

    func selectionLabel(_ id: String?) -> String {
        guard let id else { return String(localized: "No project", bundle: .module) }
        return project(id)?.name ?? String(localized: "Project unavailable", bundle: .module)
    }
}
