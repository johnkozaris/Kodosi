import KodosiBridge
import KodosiDesign
import SwiftUI

struct FoldTriangle: View {
    @Environment(\.theme) private var theme
    let collapsed: Bool

    var body: some View {
        Image(icon: .disclosure).font(scaled: 9, weight: .bold)
            .rotationEffect(.degrees(collapsed ? 0 : 90))
            .foregroundStyle(theme.colors.inkFaint).frame(width: theme.scaled(9), height: theme.scaled(9))
    }
}

struct FoldMarks<Item: Identifiable, Mark: View>: View {
    @Environment(\.theme) private var theme
    let items: [Item]
    var unread = false
    var sign: StatusSign.Form?
    @ContentBuilder let mark: (Item) -> Mark

    var body: some View {
        HStack(spacing: 5) {
            HStack(spacing: -4) {
                ForEach(items.prefix(3)) { item in
                    let shape = RoundedRectangle(cornerRadius: 4, style: .continuous)
                    mark(item).frame(width: 13, height: 13).clipShape(shape)
                        .overlay { shape.stroke(theme.colors.ground, lineWidth: 1.5) }
                }
            }
            if items.count > 3 {
                Text(verbatim: "+\(items.count - 3)")
                    .appTextStyle(.caption).monospacedDigit()
                    .foregroundStyle(theme.colors.inkFaint)
            }
            if unread {
                NewDot().transition(AnyTransition.pop)
            } else if let sign {
                StatusSign(form: sign, size: 10).transition(AnyTransition.pop)
            }
        }
        .transition(.opacity)
    }
}

struct ProjectFoldMarks: View {
    @Environment(ProjectStore.self) private var projects
    @Environment(SessionStore.self) private var sessions
    @Environment(\.theme) private var theme

    var body: some View {
        let unread = !projects.invitations.isEmpty || projects.entries.contains(where: \.unread)
        let sign = unread ? nil : projects.entries.lazy.flatMap { sessions.inProject($0.id) }.first(where: \.needsYou)?.sign
        FoldMarks(items: projects.entries, unread: unread, sign: sign) { ProjectSigil(key: $0.id, size: 13) }
            .animation(theme.motion.snappy, value: unread)
            .animation(theme.motion.snappy, value: sign)
    }
}

struct SessionFoldMarks: View {
    @Environment(AppDependencies.self) private var deps
    @Environment(\.theme) private var theme
    let ids: [String]

    var body: some View {
        let sessions = deps.sessions.sessions(ids)
        let sign = (sessions.first(where: \.needsYou) ?? sessions.first { $0.sign != nil })?.sign
        FoldMarks(items: sessions, sign: sign) { session in
            let tint = session.agent.tint(account: session.programAccount)
            let awake = session.isConnected && deps.stage.staged.contains(session.id)
            awake ? tint : theme.colors.raised.mix(with: tint, by: 0.25)
        }
    }
}
