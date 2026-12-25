import KodosiBridge
import KodosiDesign
import SwiftUI

/// The face of an agent's account, dashed while nobody is signed in, and around it the ring of its plan.
struct AccountMark: View {
    let initial: String
    let key: String
    let signedIn: Bool
    var size: CGFloat = 26
    var usage: UsageLimit?
    var loading = false
    var tint: Color?

    var body: some View {
        let ring = max(1.5, size * 0.075)
        let ringed = usage != nil || loading
        let face = ringed ? size - 2 * (ring + max(1.25, size * 0.06)) : size
        ZStack {
            if signedIn {
                PersonAvatar(name: initial, key: key, size: face, color: tint)
            } else {
                let tint = tint ?? PersonTint.color(for: key)
                AvatarLetters(initial.uppercased(), size: face)
                    .foregroundStyle(tint)
                    .frame(width: face, height: face)
                    .overlay { Circle().strokeBorder(tint, style: StrokeStyle(lineWidth: 1.2, dash: [2.6, 2.2])) }
            }
            if ringed {
                UsageRing(limit: usage, lineWidth: ring, loading: loading)
            }
        }
        .frame(width: size, height: size)
        .accessibilityHidden(true)
    }
}
