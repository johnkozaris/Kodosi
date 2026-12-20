import SwiftUI

/// The three pages about Kodosi on the web. A phone lists them as rows; a computer has room to set them side by side in one row.
public struct AboutLinks: View {
    private struct Page: Identifiable {
        let id: String
        let title: String
        let symbol: KodosiIcon
        let tint: Color

        var address: URL {
            URL(string: "https://kodosi.com/\(id)")!
        }
    }

    @Environment(\.theme) private var theme
    private let pages = [
        Page(id: "privacy", title: String(localized: "Privacy policy", bundle: .module), symbol: .shieldLock, tint: TileTint.blue),
        Page(id: "terms", title: String(localized: "Terms of use", bundle: .module), symbol: .docPlain, tint: TileTint.graphite),
        Page(id: "support", title: String(localized: "Support", bundle: .module), symbol: .support, tint: TileTint.green),
    ]

    public init() {}

    public var body: some View {
        #if os(iOS)
            ForEach(pages) { page in
                Link(destination: page.address) {
                    ListRow(page.title, symbol: page.symbol, tint: page.tint) { mark }
                }
                .buttonStyle(ListRowButtonStyle())
                .accessibilityIdentifier("settings.about.\(page.id)")
            }
        #else
            ViewThatFits(in: .horizontal) {
                HStack(spacing: 4) { links }
                VStack(alignment: .leading, spacing: 2) { links }
            }
            .padding(.horizontal, 4).padding(.vertical, 8).frame(maxWidth: .infinity, minHeight: 52, alignment: .leading)
        #endif
    }

    private var links: some View {
        ForEach(pages) { page in
            Link(destination: page.address) {
                HStack(spacing: 6) {
                    Text(page.title)
                    mark
                }
            }
            .buttonStyle(.kodosi(.ghost, size: .small))
            .accessibilityIdentifier("settings.about.\(page.id)")
        }
    }

    private var mark: some View {
        Image(icon: .open).font(scaled: 12, weight: .semibold).foregroundStyle(theme.colors.inkFaint)
    }
}
