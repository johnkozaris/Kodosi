import KodosiBridge
import SwiftUI

public struct SessionActivityText: View {
    let session: RuntimeSession
    let fallback: String?
    let showsPlace: Bool
    let naming: Bool

    public init(session: RuntimeSession, fallback: String? = nil, showsPlace: Bool = false, naming: Bool = false) {
        self.session = session
        self.fallback = fallback
        self.showsPlace = showsPlace
        self.naming = naming
    }

    private var place: TerminalPlace? {
        showsPlace && session.activity == nil ? session.place : nil
    }

    private var words: String? {
        naming ? session.name : session.activity ?? fallback
    }

    public var body: some View {
        HStack(spacing: 5) {
            if let place {
                SessionPlace(place: place)
            } else if let words {
                Text(words).lineLimit(1)
            }
            if let progress = session.progress {
                Text(Double(progress) / 100, format: .percent).monospacedDigit().lineLimit(1)
                    .layoutPriority(1)
            }
        }
    }
}

/// The line below the name of a session in a list: why a person cannot use it as usual, or else `activity`.
public struct SessionLine<Activity: View>: View {
    @Environment(\.theme) private var theme
    private let session: RuntimeSession
    private let activity: Activity

    public init(_ session: RuntimeSession, @ContentBuilder activity: () -> Activity) {
        self.session = session
        self.activity = activity()
    }

    private var opens: Bool {
        !session.unreachable && (session.connectionState == .connecting || session.status == .reconnecting)
    }

    public var body: some View {
        if let condition = session.condition {
            Text(condition.words).lineLimit(1)
                .foregroundStyle(condition.wrong ? theme.colors.caution : theme.colors.inkFaint)
                .shimmer(opens)
        } else {
            activity
        }
    }
}
