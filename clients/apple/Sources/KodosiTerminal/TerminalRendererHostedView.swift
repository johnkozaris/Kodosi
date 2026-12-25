import Foundation
import GhosttyTerminal
import KodosiLinks
#if os(macOS)
    import AppKit
#else
    import UIKit
#endif

/// The view of a terminal in a window. It belongs to one session at a time.
@MainActor
public final class TerminalRendererHostedView: TerminalView {
    weak var owner: TerminalRendererSession?
    var sessionName = ""
    /// The computer that the session runs on, when it is not this one.
    var otherComputer: String?
    var allowsFocus = true
    var allowsInput = true
    var requestedFocus = false
    var asksBeforeClipboardRead = true
    var clipboardQuestion: TerminalClipboardQuestion?
    private var updates = 0
    private var isUpdating = false
    /// It changes what SwiftUI shows, so it waits until the update of the view is over.
    private var waitingSize: TerminalGridMetrics?

    #if os(macOS)
        var focusRequest = 0
        var takesFocus = true
        var picks = 0
        /// It gets the keyboard because the person picked it.
        var isPicked = false
        var accessibilityViewportText = ""
        var isReadOnlySelectionDrag = false
        var keyOfferedToMenu: NSEvent?
    #else
        var onTap: (() -> Void)?
        let alongside = TapAlongside()
    #endif

    func update(_ change: () -> Void) {
        updates &+= 1
        let update = updates
        isUpdating = true
        change()
        Task { [weak self] in
            await Task.yield()
            guard let self, updates == update else { return }
            isUpdating = false
            if let waitingSize {
                self.waitingSize = nil
                owner?.resized(waitingSize)
            }
        }
    }

    func show(_ session: TerminalRendererSession, options: TerminalSurfaceOptions, allowsInput: Bool, visible: Bool) {
        if owner !== session || !allowsInput { cancelClipboardQuestion() }
        if owner !== session { owner?.unmount(self) }
        owner = session
        session.mount(self)
        self.allowsInput = allowsInput
        takesDrops = allowsInput
        setSurfaceVisible(visible)
        delegate = self
        self.options = options
        controller = .shared
    }

    func cancelClipboardQuestion() {
        let question = clipboardQuestion
        clipboardQuestion = nil
        question?.cancel()
    }
}

extension TerminalRendererHostedView: TerminalSurfaceViewDelegate {
    public func terminalDidAttachSurface() {
        owner?.surfaceAttached()
    }

    public func terminalDidResize(_ size: TerminalGridMetrics) {
        if isUpdating {
            waitingSize = size
        } else {
            owner?.resized(size)
        }
    }

    public func terminalDidRequestOpenURL(_ url: String, kind: TerminalOpenURLKind) {
        guard kind == .unknown else {
            return open(URL(string: url).flatMap { $0.scheme == nil ? nil : $0 } ?? URL(filePath: url))
        }
        let link = ClickedLink(url, otherComputer: otherComputer)
        switch link.decision {
        case let .open(target): open(target)
        case .ask, .refuse: review(link)
        }
    }

    public func terminalDidPasteFiles(_ files: TerminalFiles) {
        if allowsInput { owner?.pasteFiles?(files) }
    }

    public func terminalDidPastePicture(_ picture: Data) {
        if allowsInput { owner?.pastePicture?(picture) }
    }

    public func terminalDidRequestClipboardRead(_ answer: @escaping @MainActor (Bool) -> Void) {
        guard allowsInput, let owner, clipboardQuestion == nil else { return answer(false) }
        guard asksBeforeClipboardRead else { return answer(true) }
        let question = TerminalClipboardQuestion { [weak self, weak owner] allowed in
            self?.clipboardQuestion = nil
            answer(allowed && owner != nil && self?.owner === owner && self?.allowsInput == true)
        }
        clipboardQuestion = question
        present(question)
    }

    private func open(_ url: URL) {
        #if os(macOS)
            ExternalOpen.open(url)
        #else
            UIApplication.shared.open(url)
        #endif
    }

    private func review(_ link: ClickedLink) {
        #if os(macOS)
            link.review(in: window, from: .terminal)
        #else
            link.review(from: window?.rootViewController, origin: .terminal)
        #endif
    }
}

/// A person says whether a program may read what they copied. It counts once.
@MainActor
final class TerminalClipboardQuestion {
    private var reply: (@MainActor (Bool) -> Void)?
    var dismiss: (() -> Void)?

    init(_ reply: @escaping @MainActor (Bool) -> Void) {
        self.reply = reply
    }

    func answer(_ allowed: Bool) {
        let reply = reply
        self.reply = nil
        dismiss = nil
        reply?(allowed)
    }

    func cancel() {
        let dismiss = dismiss
        answer(false)
        dismiss?()
    }
}
