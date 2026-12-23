import KodosiBridge
import KodosiDesign
import SwiftUI

/// What the app tells the person at the moment. A newer notice takes its place.
public struct Notice: Identifiable, Equatable {
    public let id = UUID()
    public let message: String
    /// Something that the person asked for is done. Any other notice tells of a problem.
    public let done: Bool
    /// The sign-in that it belongs to.
    let epoch: UInt64?
}

/// Shows the notice for a moment, and otherwise what stands until the person acts.
public struct NoticeBanner<Standing: View>: View {
    @Environment(AppCore.self) private var app
    @Environment(\.theme) private var theme
    @Environment(\.accessibilityVoiceOverEnabled) private var voiceOver
    private let standing: Standing

    public init(@ContentBuilder standing: () -> Standing = { EmptyView() }) {
        self.standing = standing()
    }

    public var body: some View {
        ZStack {
            if let notice = app.notice {
                NoticePill(message: notice.message, sign: notice.done ? .status(.done) : .caution) { app.dismiss(notice) }
                    .task(id: notice.id) {
                        AccessibilityNotification.Announcement(notice.message).post()
                        guard notice.done || !voiceOver else { return }
                        try? await Task.sleep(for: .seconds(notice.done ? 6 : 8))
                        if !Task.isCancelled { app.dismiss(notice) }
                    }
                    .sensoryFeedback(notice.done ? .success : .warning, trigger: notice.id)
            } else {
                standing
            }
        }
        .animation(theme.motion.spring, value: app.notice)
    }
}
