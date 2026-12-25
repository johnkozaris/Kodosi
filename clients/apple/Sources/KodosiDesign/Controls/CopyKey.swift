import SwiftUI

/// The words of a key that copies something, and says that it did.
struct CopyLabel: View {
    let copied: Bool

    var body: some View {
        Label { Text(copied ? "Copied" : "Copy", bundle: .module) } icon: { Image(icon: copied ? .check : .copy) }
            .contentTransition(.symbolEffect(.replace))
    }
}

/// Copies and says so for a moment.
public struct CopyKey: View {
    private let text: () -> String
    private let title: LocalizedStringKey
    private let bundle: Bundle?
    private let identifier: String
    private let size: CGFloat
    @State private var receipt: String?

    public init(text: @escaping @autoclosure () -> String, title: LocalizedStringKey, identifier: String, size: CGFloat = 24) {
        self.init(text: text, title: title, bundle: nil, identifier: identifier, size: size)
    }

    init(text: @escaping @autoclosure () -> String, identifier: String, size: CGFloat = 24) {
        self.init(text: text, title: "Copy", bundle: .module, identifier: identifier, size: size)
    }

    private init(text: @escaping () -> String, title: LocalizedStringKey, bundle: Bundle?, identifier: String, size: CGFloat) {
        self.text = text
        self.title = title
        self.bundle = bundle
        self.identifier = identifier
        self.size = size
    }

    public var body: some View {
        let copied = receipt.map { $0 == text() } ?? false
        IconButton(
            title: copied ? "Copied" : title, bundle: copied ? .module : bundle, symbol: copied ? .check : .copy,
            identifier: identifier, size: size, active: copied,
        ) {
            let words = text()
            Pasteboard.copy(words)
            receipt = words
        }
        .turns($receipt, to: nil, after: .seconds(2))
        .onChange(of: copied) { _, confirmed in
            if !confirmed {
                receipt = nil
            }
        }
        #if os(iOS)
        .sensoryFeedback(.success, trigger: copied) { _, copied in copied }
        #endif
    }
}
