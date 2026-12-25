import KodosiBridge
import KodosiDesign
import SwiftUI

public struct ProjectFacts: View {
    @Environment(\.theme) private var theme
    @ScaledMetric(relativeTo: .caption) private var lock: CGFloat = 8
    let people: Int
    let sessions: Int

    public init(people: Int, sessions: Int) {
        self.people = people
        self.sessions = sessions
    }

    public var body: some View {
        HStack(spacing: 5) {
            Image(icon: .lock.fill).font(scaled: lock, weight: .semibold)
            Text(verbatim: [Counted.people(people), Counted.sessions(sessions)].joined(separator: " · "))
        }
        .appTextStyle(.caption)
        .fontWeight(.regular)
        .foregroundStyle(theme.colors.inkFaint)
        .lineLimit(1)
    }
}
