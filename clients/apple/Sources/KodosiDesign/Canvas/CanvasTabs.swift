import SwiftUI

/// Tabs above a canvas. While they fit they stand in a row with what follows the last one; else they scroll to the chosen one beside it.
struct CanvasTabs<Tabs: View, After: View>: View {
    @Environment(\.theme) private var theme
    let chosen: String?
    let height: CGFloat
    /// `reveal` scrolls to a tab. It is nil while all of them are visible.
    @ContentBuilder let tabs: (_ reveal: ((String) -> Void)?) -> Tabs
    @ContentBuilder let after: () -> After

    var body: some View {
        ViewThatFits(in: .horizontal) {
            HStack(spacing: 4) {
                tabs(nil)
                after()
                Spacer(minLength: 0)
            }
            HStack(spacing: 4) {
                ScrollViewReader { reader in
                    let reveal = { (tab: String) in withAnimation(theme.motion.snappy) { reader.scrollTo(tab) } }
                    SteadyScrollView(.horizontal) { tabs(reveal) }
                        .scrollIndicators(.never)
                        .touchRoom(height: height)
                        .onChange(of: chosen, initial: true) { _, chosen in
                            if let chosen { reveal(chosen) }
                        }
                }
                after()
            }
        }
    }
}

public extension View {
    /// Keeps which of several things the pointer is over.
    func points<Key: Equatable>(_ pointed: Binding<Key?>, at key: Key) -> some View {
        onHover { inside in
            if inside {
                pointed.wrappedValue = key
            } else if pointed.wrappedValue == key {
                pointed.wrappedValue = nil
            }
        }
    }
}
