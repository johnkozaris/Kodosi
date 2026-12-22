import SwiftUI

extension View {
    /// Tells the workbench while the person writes in this box. `restore` gives the box the keyboard after a sheet.
    func keepsKeys(_ box: WorkbenchState.MessageBox, words: @autoclosure @escaping () -> String, focused: Bool,
                   enabled: Bool = true, restore: @escaping () -> Void) -> some View
    {
        modifier(KeepsKeys(box: box, words: words, focused: focused, enabled: enabled, restore: restore))
    }
}

private struct KeepsKeys: ViewModifier {
    @Environment(AppDependencies.self) private var deps
    let box: WorkbenchState.MessageBox
    let words: () -> String
    let focused: Bool
    let enabled: Bool
    let restore: () -> Void

    func body(content: Content) -> some View {
        let workbench = deps.workbench
        content
            .onChange(of: focused) { _, focused in
                if focused {
                    workbench.write(in: box)
                } else if enabled, workbench.stageTakesKeys {
                    workbench.stopWriting(in: box)
                }
            }
            .onChange(of: words()) { _, _ in
                if focused { workbench.write(in: box) }
            }
            .onChange(of: workbench.stageTakesKeys) { _, open in
                if open, workbench.writing == box { restore() }
            }
            .onDisappear { workbench.stopWriting(in: box) }
    }
}
