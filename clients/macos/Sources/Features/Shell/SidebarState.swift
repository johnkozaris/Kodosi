import Foundation
import KodosiApp
import Observation

/// The sidebar as the person left it. It shows the sessions, or Dosi in their place.
@Observable
final class SidebarState {
    static let widths: ClosedRange<CGFloat> = 220 ... 380
    static let dosiWidths: ClosedRange<CGFloat> = 340 ... 640

    var collapsed: Bool {
        willSet { if newValue { stage.takeKeys(from: .dosi) } }
        didSet { defaults.set(collapsed, forKey: "sidebar.collapsed") }
    }

    var projectsCollapsed: Bool {
        didSet { defaults.set(projectsCollapsed, forKey: "sidebar.projects.collapsed") }
    }

    var dosiOpen: Bool {
        willSet { if !newValue { stage.takeKeys(from: .dosi) } }
        didSet { defaults.set(dosiOpen, forKey: "dosi.open") }
    }

    private(set) var width: CGFloat
    private(set) var dosiWidth: CGFloat
    private let defaults: UserDefaults
    private let stage: StageState

    init(defaults: UserDefaults, stage: StageState) {
        self.defaults = defaults
        self.stage = stage
        collapsed = defaults.bool(forKey: "sidebar.collapsed")
        projectsCollapsed = defaults.bool(forKey: "sidebar.projects.collapsed")
        dosiOpen = defaults.bool(forKey: "dosi.open")
        let kept = { (key: String) in (defaults.object(forKey: key) as? Double).map { CGFloat($0) } }
        width = kept("sidebar.width")?.clamped(to: Self.widths) ?? Metrics.sidebarWidth
        dosiWidth = kept("dosi.width")?.clamped(to: Self.dosiWidths) ?? Metrics.dosiWidth
    }

    var shownWidth: CGFloat {
        collapsed ? Metrics.sidebarRailWidth : dosiOpen ? dosiWidth : width
    }

    var foldPlace: FoldPlace {
        collapsed ? .rail : .row
    }

    /// The conversation with Dosi has the place of the sessions.
    var showsDosi: Bool {
        dosiOpen && !collapsed
    }

    func openDosi() {
        collapsed = false
        dosiOpen = true
    }

    func resize(to width: CGFloat) {
        if dosiOpen {
            dosiWidth = width.clamped(to: Self.dosiWidths)
            defaults.set(Double(dosiWidth), forKey: "dosi.width")
        } else {
            self.width = width.clamped(to: Self.widths)
            defaults.set(Double(self.width), forKey: "sidebar.width")
        }
    }
}
