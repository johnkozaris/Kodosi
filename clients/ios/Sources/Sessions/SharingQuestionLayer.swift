import KodosiBridge
import KodosiDesign
import SwiftUI

struct SharingQuestionLayer: View {
    @Environment(\.theme) private var theme
    let approvals: SharingApprovals
    let lock: AppLock

    var body: some View {
        ZStack {
            if let approval = approvals.current {
                theme.dim
                    .ignoresSafeArea()
                    .accessibilityHidden(true)
                    .transition(.opacity)
                ScrollView {
                    SharingQuestionPanel(approval: approval, covered: lock.locked) { allow in
                        approvals.answer(approval, allow: allow)
                    }
                    .padding(16)
                    .frame(maxWidth: .infinity)
                    .containerRelativeFrame(.vertical, alignment: .center)
                }
                .scrollBounceBehavior(.basedOnSize)
                .id(approval.id)
                .transition(.asymmetric(
                    insertion: .scale(scale: 0.95).combined(with: .offset(y: 18)).combined(with: .opacity),
                    removal: .opacity,
                ))
            }
        }
        .animation(theme.motion.spring, value: approvals.current?.id)
    }
}
