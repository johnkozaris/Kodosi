import KodosiBridge
import KodosiDesign
import SwiftUI

struct ChatModelKey: View {
    @Environment(AppDependencies.self) private var deps
    @Environment(\.theme) private var theme
    let session: RuntimeSession
    let name: String
    let effort: String?
    @Binding var open: Bool
    @State private var flyout: AgentActions.Flyout?

    var body: some View {
        let launcher = deps.launcher(of: session)
        let face = ChatModelFace(models: launcher?.models[session.agent.rawValue], model: name, effort: effort, opens: session.changesAgent)
        if let controls = AgentControls(session, launcher: launcher) {
            Button { open.toggle() } label: { face }
                .buttonStyle(.factKey(open: open))
                .task(id: session.program) {
                    await launcher?.refresh()
                    await controls.loadModels()
                }
                .animation(theme.motion.snappy, value: open)
                .help("Model")
                .accessibilityLabel(Text("Model"))
                .accessibilityValue(Text(verbatim: face.title))
                .accessibilityIdentifier("\(AccessibilityIdentifier.stageSession(session.id)).chat.model")
                .kodosiPopover(isPresented: $open, arrowEdge: .top, alignment: .leading) {
                    VStack(alignment: .leading, spacing: 2) {
                        AgentActions(controls: controls, stageId: AccessibilityIdentifier.stageSession(session.id), flyout: $flyout)
                    }
                    .padding(6).panelMenuWidth(220).chromeScope()
                }
                .onChange(of: open) { _, open in
                    if !open {
                        flyout = nil
                    }
                }
        } else {
            face.foregroundStyle(theme.colors.inkMuted).factKey()
        }
    }
}
