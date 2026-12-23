import KodosiBridge
import SwiftUI

/// What a person can go to with what they typed in the address field.
enum BrowserSuggestion: Identifiable, Equatable {
    case words(String)
    case page(BrowserHistory.Page)

    var id: String {
        switch self {
        case let .words(words): "words:\(words)"
        case let .page(page): page.address
        }
    }
}

struct BrowserSuggestions: View {
    @Environment(\.theme) private var theme
    @Namespace private var thumb
    let suggestions: [BrowserSuggestion]
    @Binding var choice: Int
    let open: (BrowserSuggestion) -> Void

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: Radius.md, style: .continuous)
        return VStack(alignment: .leading, spacing: 1) {
            ForEach(suggestions.enumerated(), id: \.element.id) { index, suggestion in
                Button { open(suggestion) } label: {
                    row(suggestion).background {
                        if index == choice {
                            RoundedRectangle(cornerRadius: Radius.sm, style: .continuous)
                                .fill(theme.colors.ink.opacity(0.08))
                                .matchedGeometryEffect(id: "suggestion", in: thumb)
                        }
                    }
                }
                .buttonStyle(.plain)
                .onHover { inside in
                    if inside {
                        choice = index
                    }
                }
                .accessibilityAddTraits(index == choice ? .isSelected : [])
                .accessibilityIdentifier("canvas.browser.suggestion.\(index)")
            }
        }
        .padding(4)
        .fixedSize(horizontal: false, vertical: true)
        .background { RaisedBackground(shape: shape, fill: theme.colors.raised, elevation: .lifted) }
        .animation(theme.motion.snappy, value: choice)
    }

    private func row(_ suggestion: BrowserSuggestion) -> some View {
        HStack(spacing: 8) {
            switch suggestion {
            case let .words(words):
                let searches = words.asksForSearch
                Image(icon: searches ? .search : .web).font(scaled: 10.5, weight: .semibold)
                    .foregroundStyle(theme.colors.inkFaint).frame(width: 14)
                Text(words).foregroundStyle(theme.colors.ink).lineLimit(1).truncationMode(.middle)
                if searches {
                    Text("Search with Google", bundle: .module).foregroundStyle(theme.colors.inkFaint).lineLimit(1)
                        .layoutPriority(-1)
                }
            case let .page(page):
                let bare = BrowserHistory.bare(page.address)
                Image(icon: .history).font(scaled: 10.5, weight: .semibold)
                    .foregroundStyle(theme.colors.inkFaint).frame(width: 14)
                Text(page.title.isEmpty ? bare : page.title).foregroundStyle(theme.colors.ink).lineLimit(1)
                Text(bare).foregroundStyle(theme.colors.inkFaint).lineLimit(1).truncationMode(.middle).layoutPriority(-1)
            }
            Spacer(minLength: 0)
        }
        .appTextStyle(.footnote)
        .padding(.horizontal, 8).frame(height: CanvasBar.key)
        .contentShape(Rectangle())
    }
}

private extension String {
    /// The words go to a search and not to an address.
    var asksForSearch: Bool {
        if contains("://") || hasPrefix("about:") || hasPrefix("data:") {
            return false
        }
        let host = prefix { !"/?#".contains($0) }
        if contains(where: \.isWhitespace) || host.isEmpty || host.contains("@") {
            return true
        }
        if host.hasPrefix("[") {
            return false
        }
        var name = host
        var port = false
        if let colon = host.lastIndex(of: ":") {
            let digits = host[host.index(after: colon)...]
            guard digits.allSatisfy(\.isASCIIDigit) else { return true }
            name = host[..<colon]
            port = !digits.isEmpty
        }
        let labels = name.lowercased().split(separator: ".", omittingEmptySubsequences: false)
        let last = labels.last ?? ""
        let address = labels.count == 4 && labels.allSatisfy { label in
            (1 ... 3).contains(label.count) && label.allSatisfy(\.isASCIIDigit) && (label.count == 1 || label.first != "0")
                && (Int(label) ?? 256) <= 255
        }
        let local = last == "localhost" || last == "local" || address || (labels.count == 1 && port)
        let domain = labels.count > 1 && last.utf8.count >= 2 && last.allSatisfy(\.isLetter)
        return !local && !domain
    }
}

private extension Character {
    var isASCIIDigit: Bool {
        isASCII && isWholeNumber
    }
}
