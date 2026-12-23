import SwiftUI
import UIKit

/// Something that lies over the app and all that it presents, in a window of its own.
struct WindowAbove<Content: View>: UIViewRepresentable {
    let level: UIWindow.Level
    let shows: Bool
    /// It has the keyboard, and what lies below loses it.
    let takesKeys: Bool
    /// The time that its content has to leave.
    var leaving = Duration.zero
    let content: () -> Content

    func makeUIView(context _: Context) -> WindowAnchor {
        WindowAnchor(level: level, leaving: leaving)
    }

    func updateUIView(_ anchor: WindowAnchor, context _: Context) {
        anchor.show(shows ? { UIHostingController(rootView: content()) } : nil, takesKeys: takesKeys)
    }

    static func dismantleUIView(_ anchor: WindowAnchor, coordinator _: ()) {
        anchor.close()
    }
}

final class WindowAnchor: UIView {
    private let level: UIWindow.Level
    private let leaving: Duration
    private var content: (() -> UIViewController)?
    private var takesKeys = false
    private var closing: Task<Void, Never>?
    private(set) var shown: UIWindow?

    init(level: UIWindow.Level, leaving: Duration = .zero) {
        self.level = level
        self.leaving = leaving
        super.init(frame: .zero)
        isUserInteractionEnabled = false
        accessibilityElementsHidden = true
    }

    @available(*, unavailable)
    required init?(coder _: NSCoder) {
        nil
    }

    func show(_ content: (() -> UIViewController)?, takesKeys: Bool) {
        self.content = content
        self.takesKeys = takesKeys
        update()
    }

    func close() {
        closing?.cancel()
        closing = nil
        giveKeysBack()
        shown?.isHidden = true
        shown = nil
    }

    override func didMoveToWindow() {
        super.didMoveToWindow()
        update()
    }

    private func update() {
        guard let content else { return leave() }
        closing?.cancel()
        closing = nil
        guard let main = window, let scene = main.windowScene else { return }
        let shown = shown ?? made(in: scene, content)
        self.shown = shown
        shown.isUserInteractionEnabled = true
        shown.isHidden = false
        if takesKeys, !shown.isKeyWindow {
            main.endEditing(true)
            shown.makeKey()
        } else if !takesKeys {
            giveKeysBack()
        }
    }

    private func made(in scene: UIWindowScene, _ content: () -> UIViewController) -> UIWindow {
        let made = UIWindow(windowScene: scene)
        made.windowLevel = level
        let root = content()
        root.view.backgroundColor = .clear
        made.rootViewController = root
        return made
    }

    private func leave() {
        guard let shown, closing == nil else { return }
        guard leaving > .zero else { return close() }
        shown.isUserInteractionEnabled = false
        giveKeysBack()
        closing = Task { [weak self, leaving] in
            try? await Task.sleep(for: leaving)
            if !Task.isCancelled { self?.close() }
        }
    }

    private func giveKeysBack() {
        if shown?.isKeyWindow == true { window?.makeKey() }
    }
}
