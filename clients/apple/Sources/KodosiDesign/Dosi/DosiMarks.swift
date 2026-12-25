import KodosiBridge
import SwiftUI

struct DosiMini: View {
    @Environment(DosiPlace.self) private var place
    @Environment(\.theme) private var theme
    let tool: DosiTool

    var body: some View {
        if tool.target?.kind == .terminals, !place.sessions().isEmpty {
            HStack(spacing: -5) {
                ForEach(place.sessions().prefix(3)) { AgentMark(session: $0, size: 14).cutOut() }
            }
        } else if tool.target?.kind == .projects, !place.projects().isEmpty {
            HStack(spacing: -5) {
                ForEach(place.projects().prefix(3)) { ProjectSigil(key: $0.id, size: 14).cutOut() }
            }
        } else if DosiTargetMark.shows(tool.target, in: place) {
            DosiTargetMark(target: tool.target, size: 14)
        } else {
            Image(icon: tool.symbol).font(.system(size: 7.5, weight: .bold)).foregroundStyle(theme.colors.inkMuted)
                .frame(width: 14, height: 14)
                .background(theme.colors.lifted, in: RoundedRectangle(cornerRadius: 4, style: .continuous))
        }
    }
}

/// The mark of the one session, project or agent that a step was about.
struct DosiTargetMark: View {
    @Environment(DosiPlace.self) private var place
    let target: DosiTarget?
    let size: CGFloat

    @MainActor static func shows(_ target: DosiTarget?, in place: DosiPlace) -> Bool {
        switch target?.kind {
        case .terminal: target.flatMap { place.terminal($0.value) } != nil
        case .project, .agent: true
        default: false
        }
    }

    var body: some View {
        switch target?.kind {
        case .terminal:
            if let session = target.flatMap({ place.terminal($0.value) }) { AgentMark(session: session, size: size) }
        case .project: ProjectSigil(key: target.map { place.project($0.value)?.id ?? $0.value } ?? "", size: size)
        case .agent: AgentMark(kind: AgentKind(program: target?.value ?? ""), size: size)
        default: EmptyView()
        }
    }
}

extension View {
    /// Keeps marks that overlap apart.
    func cutOut() -> some View {
        modifier(CutOut())
    }
}

private struct CutOut: ViewModifier {
    @Environment(\.theme) private var theme

    func body(content: Content) -> some View {
        content.overlay { RoundedRectangle(cornerRadius: 4.2, style: .continuous).stroke(theme.colors.ground, lineWidth: 1.5) }
    }
}
