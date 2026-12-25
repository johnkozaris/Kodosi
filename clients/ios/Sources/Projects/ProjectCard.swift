import KodosiBridge
import KodosiDesign
import SwiftUI

struct ProjectCard: View {
    @Environment(AppModel.self) private var model
    @Environment(\.theme) private var theme
    let project: ProjectEntry
    let open: () -> Void

    var body: some View {
        let sessions = model.sessions.inProject(project.id)
        Button(action: open) {
            VStack(alignment: .leading, spacing: 0) {
                HStack(alignment: .top) {
                    ProjectSigil(key: project.id, size: 44)
                    Spacer()
                    if project.unread {
                        NewDot().padding(4)
                    } else if model.projects.isOwner(of: project.id) {
                        Tag(text: String(localized: "Yours"))
                    }
                }
                Spacer(minLength: 14)
                Text(project.name).appTextStyle(.headline).foregroundStyle(theme.colors.ink).lineLimit(1)
                latest(sessions).padding(.top, 3)
                agents(sessions).padding(.top, 6).controlHeight(24)
            }
            .padding(16).frame(maxWidth: .infinity, alignment: .leading)
            .frame(minHeight: 132)
        }
        .buttonStyle(CardButtonStyle(radius: Radius.xl, rise: 2))
        .accessibilityValue(project.unread ? Text("New messages") : Text(verbatim: ""))
        .animation(theme.motion.snappy, value: project.unread)
    }

    private func latest(_ sessions: [RuntimeSession]) -> some View {
        let last = model.projects.snapshots[project.id]?.messages.last
        return HStack(alignment: .firstTextBaseline, spacing: 8) {
            words(of: last)
                .appTextStyle(.footnote)
                .lineLimit(2)
                .multilineTextAlignment(.leading)
                .frame(maxWidth: .infinity, alignment: .leading)
            if sessions.contains(where: \.needsYou) {
                StatusSign(form: .hand)
            } else if let date = last.flatMap({ ProjectDates.parse($0.createdAt) }) {
                Text(ProjectDates.short(date))
                    .appTextStyle(.caption)
                    .foregroundStyle(theme.colors.inkFaint)
            }
        }
    }

    @ContentBuilder
    private func words(of last: ProjectMessage?) -> some View {
        if let last {
            let author = model.projects.isOwn(last) ? String(localized: "You") : last.agent ?? last.authorName
            let text = MessageText.plain(last.text)
                .split(whereSeparator: \.isNewline).joined(separator: " ")
            Text("\(Text(verbatim: author).foregroundStyle(theme.colors.ink)): \(Text(verbatim: text))")
                .foregroundStyle(theme.colors.inkMuted)
        } else if model.projects.snapshots[project.id] != nil {
            Text("No messages yet").foregroundStyle(theme.colors.inkFaint)
        }
    }

    private func agents(_ sessions: [RuntimeSession]) -> some View {
        HStack(spacing: 6) {
            if sessions.isEmpty {
                Text("No sessions yet").appTextStyle(.footnote).foregroundStyle(theme.colors.inkFaint)
            } else {
                HStack(spacing: -4) {
                    ForEach(sessions.prefix(5)) { session in
                        AgentMark(session: session, size: 18, activity: session.mark(rested: .awake))
                    }
                }
                Text(sessions.contains(where: \.working) ? String(localized: "Working") : Counted.sessions(sessions.count))
                    .appTextStyle(.footnote).foregroundStyle(theme.colors.inkMuted)
            }
        }
    }
}
