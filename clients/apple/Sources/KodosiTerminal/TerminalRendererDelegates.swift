#if os(iOS)
    import UIKit
#endif
import Foundation
import GhosttyTerminal
import KodosiLinks

@MainActor
final class TerminalRendererDelegateProxy:
    TerminalSurfaceGridResizeDelegate,
    TerminalSurfaceLifecycleDelegate,
    TerminalSurfaceOpenURLDelegate,
    TerminalSurfaceClipboardReadDelegate,
    TerminalSurfacePasteDelegate
{
    weak var session: TerminalRendererSession?
    var clipboardReadRequested: ((@escaping @MainActor (Bool) -> Void) -> Void)?
    var filesPasted: ((TerminalFiles) -> Void)?
    var picturePasted: ((Data) -> Void)?
    var otherComputer: String?
    var linkReviewRequested: ((ClickedLink) -> Void)?
    var opensLink: (URL) -> Void = { url in
        #if os(macOS)
            ExternalOpen.open(url)
        #elseif os(iOS)
            UIApplication.shared.open(url)
        #endif
    }

    private var updateGeneration: UInt64 = 0
    private var isUpdating = false
    /// It changes what SwiftUI shows, so it waits until the update of the view is over.
    private var waitingSize: TerminalGridMetrics?

    func beginViewUpdate() {
        updateGeneration &+= 1
        isUpdating = true
    }

    func endViewUpdate() {
        let generation = updateGeneration
        Task { [weak self] in
            await Task.yield()
            guard let self, updateGeneration == generation else { return }
            isUpdating = false
            if let waitingSize {
                self.waitingSize = nil
                session?.resized(waitingSize)
            }
        }
    }

    func terminalDidResize(_ size: TerminalGridMetrics) {
        if isUpdating {
            waitingSize = size
        } else {
            session?.resized(size)
        }
    }

    func terminalDidAttachSurface() {
        session?.surfaceAttached()
    }

    func terminalDidRequestOpenURL(_ url: String, kind: TerminalOpenURLKind) {
        guard kind == .unknown else {
            return opensLink(URL(string: url).flatMap { $0.scheme == nil ? nil : $0 } ?? URL(filePath: url))
        }
        let link = ClickedLink(url, otherComputer: otherComputer)
        switch link.decision {
        case let .open(target):
            opensLink(target)
        case .ask, .refuse:
            linkReviewRequested?(link)
        }
    }

    func terminalDidPasteFiles(_ files: TerminalFiles) {
        filesPasted?(files)
    }

    func terminalDidPastePicture(_ picture: Data) {
        picturePasted?(picture)
    }

    func terminalDidRequestClipboardRead(_ answer: @escaping @MainActor (Bool) -> Void) {
        guard let clipboardReadRequested else { return answer(false) }
        clipboardReadRequested(answer)
    }
}
