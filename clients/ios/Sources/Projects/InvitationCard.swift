import KodosiBridge
import KodosiDesign
import SwiftUI

struct InvitationCard: View {
    @Environment(AppModel.self) private var model
    @Environment(\.theme) private var theme
    let invitation: ProjectInvitationEntry
    let joined: (String) -> Void
    @State private var answering: Bool?
    @State private var accepted = 0

    private var identifier: String {
        "projects.invitation.\(AccessibilityIdentifier.token(invitation.id))"
    }

    var body: some View {
        AnswerCard {
            identity
        } keys: { stacked in
            if stacked {
                joinKey(wide: true)
                declineKey(wide: true)
            } else {
                declineKey(wide: false)
                joinKey(wide: false)
            }
        }
        .disabled(answering != nil)
        .swipeKeys(edge: .leading, allowsFullSwipe: true) {
            Button { answer(true) } label: { Label("Join", icon: .check) }
                .tint(theme.colors.accent)
        }
        .swipeKeys(edge: .trailing, allowsFullSwipe: true) {
            Button { answer(false) } label: { Label("Not now", icon: .close) }
                .tint(TileTint.graphite)
        }
        .sensoryFeedback(.success, trigger: accepted)
        .accessibilityIdentifier(identifier)
    }

    private var identity: some View {
        HStack(spacing: 14) {
            ProjectSigil(key: invitation.projectId, size: 40)
            VStack(alignment: .leading, spacing: 2) {
                Text(invitation.projectName).appTextStyle(.headline).foregroundStyle(theme.colors.ink)
                Text("\(invitation.inviterName) invited you").appTextStyle(.footnote).foregroundStyle(theme.colors.inkMuted)
            }
        }
    }

    private func declineKey(wide: Bool) -> some View {
        Button { answer(false) } label: { Text("Not now").frame(maxWidth: wide ? .infinity : nil) }
            .buttonStyle(.kodosi(.ghost))
            .accessibilityIdentifier("\(identifier).decline")
    }

    private func joinKey(wide: Bool) -> some View {
        Button { answer(true) } label: {
            Text(answering == true ? "Joining…" : "Join").shimmer(answering == true).frame(maxWidth: wide ? .infinity : nil)
        }
        .buttonStyle(.kodosi(.primary))
        .accessibilityIdentifier("\(identifier).join")
    }

    private func answer(_ accept: Bool) {
        guard answering == nil else { return }
        answering = accept
        Task {
            defer { answering = nil }
            do {
                try await model.projects.respond(to: invitation, accept: accept)
                if accept {
                    accepted += 1
                    joined(invitation.projectId)
                }
            } catch {
                model.commands.report(error)
            }
        }
    }
}
