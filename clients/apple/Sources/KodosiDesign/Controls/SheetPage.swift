#if os(iOS)
    import SwiftUI

    /// The key that leaves a sheet: it closes what only showed something, or cancels what would do something.
    public enum SheetLeave {
        case close(String)
        case cancel(String, busy: Bool = false)

        var busy: Bool {
            if case let .cancel(_, busy) = self { busy } else { false }
        }
    }

    public extension View {
        /// The page of a sheet. With a width, its content scrolls in one column.
        func sheetPage(
            _ title: Text, width: CGFloat? = nil, detents: Set<PresentationDetent> = [.large], leave: SheetLeave,
            @ContentBuilder confirm: () -> some View = { EmptyView() },
        ) -> some View {
            modifier(SheetPage(title: title, width: width, detents: detents, leave: leave, confirm: confirm()))
        }

        /// The bar of a sheet that brings its own navigation.
        func sheetBar(
            _ title: Text, leave: SheetLeave, dismiss: @escaping () -> Void, @ContentBuilder confirm: () -> some View = { EmptyView() },
        ) -> some View {
            modifier(SheetBar(title: title, leave: leave, dismiss: dismiss, confirm: confirm()))
        }
    }

    private struct SheetPage<Confirm: View>: ViewModifier {
        @Environment(\.dismiss) private var dismiss
        let title: Text
        let width: CGFloat?
        let detents: Set<PresentationDetent>
        let leave: SheetLeave
        let confirm: Confirm

        func body(content: Content) -> some View {
            NavigationStack {
                Group {
                    if let width {
                        ScrollView {
                            content.frame(maxWidth: width).frame(maxWidth: .infinity).padding(20)
                        }
                        .scrollBounceBehavior(.basedOnSize)
                        .scrollDismissesKeyboard(.interactively)
                    } else {
                        content
                    }
                }
                .sheetBar(title, leave: leave, dismiss: { dismiss() }) { confirm }
            }
            .presentationDetents(detents)
            .kodosiSheet()
            .interactiveDismissDisabled(leave.busy)
        }
    }

    private struct SheetBar<Confirm: View>: ViewModifier {
        @Environment(\.theme) private var theme
        let title: Text
        let leave: SheetLeave
        let dismiss: () -> Void
        let confirm: Confirm

        func body(content: Content) -> some View {
            content
                .background(theme.colors.surface)
                .navigationTitle(title)
                .navigationBarTitleDisplayMode(.inline)
                .toolbar {
                    ToolbarItem(placement: .cancellationAction) { leaveKey }
                        .sharedBackgroundVisibility(.hidden)
                    if Confirm.self != EmptyView.self {
                        ToolbarItem(placement: .confirmationAction) { confirm.buttonStyle(.kodosi(.primary, size: .small)).fixedSize() }
                            .sharedBackgroundVisibility(.hidden)
                    }
                }
        }

        @ContentBuilder private var leaveKey: some View {
            switch leave {
            case let .close(identifier):
                IconButton(title: "Close", bundle: .module, symbol: .close, identifier: identifier, size: 32, action: dismiss)
            case let .cancel(identifier, busy):
                Button(action: dismiss) { Text("Cancel", bundle: .module) }
                    .buttonStyle(.kodosi(.ghost, size: .small))
                    .fixedSize()
                    .disabled(busy)
                    .accessibilityIdentifier(identifier)
            }
        }
    }
#endif
