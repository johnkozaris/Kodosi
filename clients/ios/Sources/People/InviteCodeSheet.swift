import KodosiBridge
import KodosiDesign
import SwiftUI

struct InviteCodeSheet: View {
    @Environment(AppModel.self) private var model
    @Environment(\.theme) private var theme

    private var people: PeopleStore {
        model.people
    }

    var body: some View {
        VStack(spacing: 22) {
            card
                .arrive()
            Text("Your friend scans this code with their camera to add you.")
                .appTextStyle(.callout)
                .foregroundStyle(theme.colors.inkMuted)
                .multilineTextAlignment(.center)
                .fixedSize(horizontal: false, vertical: true)
                .arrive(delay: 0.04)
            if let invite = people.ownInvite {
                ShareLink(item: invite, preview: SharePreview(Text("My Kodosi invite"))) {
                    Label("Share my invite", icon: .share)
                        .frame(maxWidth: .infinity)
                }
                .buttonStyle(.kodosi(.secondary, size: .large))
                .accessibilityIdentifier("people.invite.share")
                .transition(.opacity)
            }
        }
        .animation(theme.motion.soft, value: people.ownInviteCode)
        .sheetPage(Text("Your invite"), width: 400, leave: .close("people.invite.close"))
        .task { people.loadInvite() }
    }

    private var card: some View {
        ScanCodeCard {
            if let rows = people.ownInviteCode {
                ScanCode(rows: rows)
                    .accessibilityElement()
                    .accessibilityLabel(Text("QR code of your invite"))
                    .accessibilityAddTraits(.isImage)
                    .accessibilityIdentifier("people.invite.code")
                    .transition(.opacity)
            } else if people.fetchingInvite {
                Spinner(size: 18)
            } else {
                Button("Try again") { people.loadInvite() }
                    .buttonStyle(.kodosi(.secondary))
                    .accessibilityIdentifier("people.invite.retry")
            }
        }
        .frame(maxWidth: 360)
    }
}
