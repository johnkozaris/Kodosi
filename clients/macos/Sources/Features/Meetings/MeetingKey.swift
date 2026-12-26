import KodosiBridge
import KodosiDesign
import SwiftUI

/// Starts a meeting's recording for a session's agent, or for Dosi when it has no target, and stops the one
/// that runs. The picker opens upward: every place of the key is at the foot of the window.
struct MeetingKey: View {
    @Environment(AppDependencies.self) private var deps
    @State private var choosing = false
    var target: MeetingTarget?
    var size: CGFloat = 28

    var body: some View {
        let listener = deps.listener
        let recording = listener.busy && listener.target == target
        let identifier = target.map { "\(AccessibilityIdentifier.stageSession($0.sessionId)).meeting" } ?? "dosi.listen"
        let title: LocalizedStringKey = recording ? "Stop listening" : "Record meeting"
        let press = {
            if recording {
                listener.stop()
            } else {
                choosing = true
            }
        }
        // The chat has a stop key of its own. Its meeting keeps the waveform while recording.
        IconButton(title: title, symbol: recording && target == nil ? .stop : .listen, identifier: identifier,
                   size: size, active: recording, open: choosing, action: press)
            .disabled(listener.phase == .stopping || (!recording && (listener.busy || listener.recordingOnHost)))
            .kodosiPopover(isPresented: $choosing, arrowEdge: .top, alignment: target == nil ? .trailing : .leading) {
                MeetingStart(target: target, identifier: identifier) { choosing = false }
            }
            .onChange(of: target) { choosing = false }
    }
}
