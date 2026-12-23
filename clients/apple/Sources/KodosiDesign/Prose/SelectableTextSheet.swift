import KodosiBridge
import KodosiLinks
import SwiftUI
#if os(macOS)
    import AppKit
#else
    import UIKit
#endif

@MainActor
@Observable
final class SelectedWords {
    private(set) var isEmpty = true
    @ObservationIgnored private weak var storage: NSTextStorage?
    @ObservationIgnored private var range = NSRange()

    func update(_ storage: NSTextStorage?, range: NSRange) {
        self.storage = storage
        self.range = range
        let empty = storage == nil || range.length == 0 || range.location == NSNotFound
        if empty != isEmpty {
            isEmpty = empty
        }
    }

    var words: String {
        guard !isEmpty, let storage, range.location >= 0, range.location <= storage.length,
              range.length > 0, range.length <= storage.length - range.location else { return "" }
        return (storage.string as NSString).substring(with: range)
    }
}

#if os(macOS)
    struct SelectableTextSheet: View {
        let text: String
        let quote: ((String) -> Void)?
        @Environment(\.dismiss) private var dismiss
        @State private var selected = SelectedWords()

        var body: some View {
            VStack(alignment: .leading, spacing: 10) {
                Text("Quote selection", bundle: .module).appTextStyle(.headline)
                QuoteSelection(text: text, selected: selected)
                HStack {
                    Spacer()
                    Button { dismiss() } label: { Text("Cancel", bundle: .module) }
                        .keyboardShortcut(.cancelAction)
                    Button {
                        let words = selected.isEmpty ? text : selected.words
                        if !words.isEmpty { quote?(words) }
                        dismiss()
                    } label: {
                        Text(selected.isEmpty ? "Quote message" : "Quote selection", bundle: .module)
                    }
                    .keyboardShortcut(.defaultAction)
                    .disabled(quote == nil)
                }
            }
            .padding(16).frame(minWidth: 350, idealWidth: 460, minHeight: 230, idealHeight: 330)
        }
    }

    private struct QuoteSelection: NSViewRepresentable {
        let text: String
        let selected: SelectedWords

        final class Coordinator: NSObject, NSTextViewDelegate {
            let selected: SelectedWords
            init(_ selected: SelectedWords) {
                self.selected = selected
            }

            func textViewDidChangeSelection(_ notification: Notification) {
                guard let view = notification.object as? NSTextView else { return }
                selected.update(view.textStorage, range: view.selectedRange())
            }
        }

        func makeCoordinator() -> Coordinator {
            Coordinator(selected)
        }

        func makeNSView(context: Context) -> NSScrollView {
            let scroll = NSTextView.scrollableTextView()
            guard let view = scroll.documentView as? NSTextView else { return scroll }
            view.isEditable = false
            view.isSelectable = true
            view.isRichText = false
            view.font = .preferredFont(forTextStyle: .body)
            view.textContainerInset = NSSize(width: 8, height: 8)
            view.string = text
            view.delegate = context.coordinator
            view.setAccessibilityIdentifier("chat.quote.selection")
            return scroll
        }

        func updateNSView(_: NSScrollView, context _: Context) {}
    }
#else
    public struct SelectableTextSheet: View {
        @Environment(\.theme) private var theme
        @Environment(\.dismiss) private var dismiss
        @Environment(\.chatCanvas) private var canvas
        @Environment(\.openURL) private var openURL
        @State private var afterDismiss: (() -> Void)?
        let text: String
        let quote: ((String) -> Void)?
        @State private var selection = SelectedWords()

        public init(text: String, quote: ((String) -> Void)? = nil) {
            self.text = text
            self.quote = quote
        }

        public var body: some View {
            SelectableText(text: text, selection: selection, open: open)
                .padding(.horizontal, 16)
                .sheetPage(Text("Select text", bundle: .module), detents: [.medium, .large], leave: .close("text.select.done")) {
                    if let quote {
                        Button {
                            let words = selection.words
                            if !words.isEmpty { quote(words) }
                            dismiss()
                        } label: { Text("Quote selection", bundle: .module) }
                            .disabled(selection.isEmpty)
                    }
                }
                .onDisappear { afterDismiss?() }
        }

        private func open(_ url: URL) {
            // The session cannot present its full-screen canvas behind a selection sheet.
            if let show = canvas?.action(for: url.written) {
                afterDismiss = show
                dismiss()
            } else {
                openURL(url)
            }
        }
    }

    private struct SelectableText: UIViewRepresentable {
        let text: String
        let selection: SelectedWords
        let open: (URL) -> Void
        @Environment(\.theme) private var theme
        @Environment(\.proseFolder) private var folder
        @Environment(\.proseShown) private var shown
        @Environment(\.dynamicTypeSize) private var typeSize
        @Environment(\.legibilityWeight) private var weight

        struct Content: Equatable {
            let words: ProseReading.Words
            let color: Color
            let font: AppFont
            let size: DynamicTypeSize
            let weight: LegibilityWeight?
        }

        final class Shown: NSObject, UITextViewDelegate {
            var content: Content?
            var openURL: ((URL) -> Void)?
            let selection: SelectedWords

            init(_ selection: SelectedWords) {
                self.selection = selection
            }

            private func open(_ url: URL) -> UIAction {
                UIAction(title: String(localized: "Open", bundle: .module)) { [weak self] _ in
                    self?.openURL?(url)
                }
            }

            func textView(_: UITextView, primaryActionFor item: UITextItem, defaultAction: UIAction) -> UIAction? {
                guard case let .link(url) = item.content else { return defaultAction }
                return open(url)
            }

            func textView(_: UITextView, menuConfigurationFor item: UITextItem, defaultMenu: UIMenu) -> UITextItem.MenuConfiguration? {
                guard case let .link(url) = item.content else { return .init(menu: defaultMenu) }
                let copy = UIAction(title: String(localized: "Copy Link", bundle: .module)) { _ in
                    Pasteboard.copy(url.absoluteString)
                }
                return .init(preview: nil, menu: UIMenu(title: url.absoluteString, children: [open(url), copy]))
            }

            func textViewDidChangeSelection(_ textView: UITextView) {
                selection.update(textView.textStorage, range: textView.selectedRange)
            }
        }

        func makeCoordinator() -> Shown {
            Shown(selection)
        }

        func makeUIView(context: Context) -> UITextView {
            let view = UITextView()
            view.isEditable = false
            view.isSelectable = true
            view.delegate = context.coordinator
            view.backgroundColor = .clear
            view.adjustsFontForContentSizeCategory = true
            view.textContainerInset = UIEdgeInsets(top: 16, left: 0, bottom: 24, right: 0)
            view.accessibilityIdentifier = "text.select.text"
            return view
        }

        func updateUIView(_ view: UITextView, context: Context) {
            view.tintColor = UIColor(theme.colors.accent)
            context.coordinator.openURL = open
            let words = ProseReading.Words(text: text, folder: folder, shown: shown)
            let content = Content(words: words, color: theme.colors.ink, font: theme.appFont, size: typeSize, weight: weight)
            let previous = context.coordinator.content
            guard previous != content else { return }
            context.coordinator.content = content
            let range = view.selectedRange
            view.attributedText = SelectableProse(theme: theme, environment: context.environment).text(words)
            if previous?.words.text == text, range.location != NSNotFound, NSMaxRange(range) <= view.textStorage.length {
                view.selectedRange = range
            }
        }
    }

    @MainActor private struct SelectableProse {
        let theme: AppTheme
        let environment: EnvironmentValues

        private func pen(_ look: LiveLook) -> LivePen {
            LivePen(look, font: look.font(theme, size: environment.dynamicTypeSize), theme: theme, environment: environment)
        }

        func text(_ words: ProseReading.Words) -> NSAttributedString {
            let shown = NSMutableAttributedString()
            let body = pen(.body(quoted: false))
            for block in words.parse() {
                if shown.length > 0 {
                    shown.append(body.code(block.lists.isEmpty ? "\n\n" : "\n"))
                }
                let sign = block.mark?.label(at: 0)
                shown.append(body.code(block.listIndent() + (sign.map { $0 + " " } ?? "")))
                switch block.body {
                case let .text(runs):
                    shown.append(body.text(runs, interactive: true))
                case let .heading(level, runs):
                    shown.append(pen(.heading(level)).text(runs, interactive: true))
                case let .code(_, lines):
                    shown.append(pen(.code).code(lines))
                case let .table(table):
                    shown.append(self.table(table, body: body))
                case .rule:
                    break
                }
            }
            return shown
        }

        private func table(_ table: ProseTable, body: LivePen) -> NSAttributedString {
            let rows = (table.header.isEmpty ? [] : [(table.header, pen(.heading(3)))]) + table.rows.map { ($0, body) }
            let columns = table.sides.count
            let cells = rows.map { row, pen in row.map { pen.text($0, interactive: true) } }
            var stops: [NSTextTab] = []
            var end: CGFloat = 0
            for column in 0 ..< max(columns - 1, 0) {
                end += (cells.map { ceil($0[column].size().width) }.max() ?? 0) + 18
                stops.append(NSTextTab(textAlignment: .natural, location: end))
            }
            let paragraph = NSMutableParagraphStyle()
            paragraph.tabStops = stops
            paragraph.paragraphSpacing = 7
            let shown = NSMutableAttributedString()
            for (index, row) in cells.enumerated() {
                if index > 0 {
                    shown.append(body.code("\n"))
                }
                for (column, cell) in row.enumerated() {
                    if column > 0 {
                        shown.append(body.code("\t"))
                    }
                    shown.append(cell)
                }
            }
            shown.addAttribute(.paragraphStyle, value: paragraph, range: NSRange(location: 0, length: shown.length))
            return shown
        }
    }
#endif
