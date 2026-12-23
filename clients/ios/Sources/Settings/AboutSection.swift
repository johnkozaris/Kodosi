import KodosiDesign
import SwiftUI

struct AboutSection: View {
    @Environment(\.theme) private var theme

    private var version: String {
        let info = Bundle.main.infoDictionary
        let short = info?["CFBundleShortVersionString"] as? String ?? "0"
        let build = info?["CFBundleVersion"] as? String ?? "0"
        return "\(short) (\(build))"
    }

    var body: some View {
        ListGroup(title: "About") {
            ListRow(String(localized: "Version"), symbol: .about, tint: TileTint.blue) {
                Text(verbatim: version)
                    .appTextStyle(.body)
                    .monospacedDigit()
                    .foregroundStyle(theme.colors.inkMuted)
                    .textSelection(.enabled)
            }
            .accessibilityElement(children: .combine)
            .accessibilityIdentifier("settings.about.version")
            NavigationLink {
                LicensesView()
            } label: {
                ListRow(String(localized: "Open-source licenses"), symbol: .doc, tint: TileTint.graphite) {
                    Disclosure()
                }
            }
            .buttonStyle(ListRowButtonStyle())
            .accessibilityIdentifier("settings.about.licenses")
            AboutLinks()
        }
    }
}
