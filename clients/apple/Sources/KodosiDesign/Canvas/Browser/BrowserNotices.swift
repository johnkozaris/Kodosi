import KodosiBridge
import SwiftUI
import UniformTypeIdentifiers
#if os(macOS)
    import AppKit
#endif

struct DownloadNotice: View {
    @Environment(\.theme) private var theme
    let download: BrowserWindow.Download
    let session: RuntimeSession
    let dismiss: () -> Void

    var body: some View {
        let message = if !download.done {
            String(localized: "Downloading \(download.fileName)", bundle: .module)
        } else if let host = session.otherComputer {
            String(localized: "Downloaded \(download.fileName) on \(host)", bundle: .module)
        } else {
            String(localized: "Downloaded \(download.fileName)", bundle: .module)
        }
        HStack(alignment: download.done ? .firstTextBaseline : .center, spacing: 9) {
            if download.done {
                Image(icon: .check).font(scaled: 10, weight: .bold).foregroundStyle(theme.colors.ready)
            } else {
                Spinner(size: 12)
            }
            VStack(alignment: .leading, spacing: 5) {
                Text(message).foregroundStyle(theme.colors.ink).lineLimit(1).truncationMode(.middle)
                #if os(macOS)
                    if let file = download.localFile(in: session) {
                        Button {
                            NSWorkspace.shared.activateFileViewerSelecting([file])
                            dismiss()
                        } label: {
                            Text("Show in Finder", bundle: .module).foregroundStyle(theme.colors.accentStrong)
                        }
                        .buttonStyle(.plain)
                        .accessibilityIdentifier("canvas.browser.reveal")
                    }
                #endif
            }
            RemoveKey(size: CanvasBar.close, title: String(localized: "Dismiss", bundle: .module),
                      identifier: "canvas.browser.dismissDownload", action: dismiss)
        }
        .appTextStyle(.footnote)
        .padding(.horizontal, 12).padding(.vertical, 9)
        .raised(Radius.lg, fill: theme.colors.lifted, elevation: .floating)
        .accessibilityIdentifier("canvas.browser.download")
        .onChange(of: download, initial: true) { _, _ in
            AccessibilityNotification.Announcement(message).post()
        }
    }
}

struct GettingBrowser: View {
    @Environment(\.theme) private var theme
    let percent: Int

    var body: some View {
        VStack(spacing: 10) {
            Spinner(size: 18)
            Text("Getting the browser, \(percent)%", bundle: .module)
                .appTextStyle(.footnote).monospacedDigit().foregroundStyle(theme.colors.inkMuted)
        }
    }
}

struct BrowserFilePicker: View {
    let feed: BrowserFeed
    let chooser: BrowserWindow.Chooser
    @State private var picking = false

    var body: some View {
        Color.clear
            .onAppear { picking = true }
            .fileImporter(isPresented: $picking, allowedContentTypes: [.item], allowsMultipleSelection: chooser.several) { result in
                Task { await feed.give((try? result.get()) ?? [], to: chooser) }
            } onCancellation: {
                Task { await feed.give([], to: chooser) }
            }
    }
}
