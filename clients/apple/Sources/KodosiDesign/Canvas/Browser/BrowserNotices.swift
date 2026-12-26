import KodosiBridge
import SwiftUI
import UniformTypeIdentifiers
#if os(macOS)
    import AppKit
#endif

#if os(macOS)
    struct BrowserDownloads: View {
        let feed: BrowserFeed
        let session: RuntimeSession
        @State private var open = false

        var body: some View {
            IconButton(title: "Downloads", bundle: .module, symbol: .download, identifier: "canvas.browser.downloads",
                       size: CanvasBar.key, open: open) { open.toggle() }
                .kodosiPopover(isPresented: $open, alignment: .trailing) {
                    VStack(alignment: .leading, spacing: 10) {
                        Text("Downloads", bundle: .module).appTextStyle(.subhead).fontWeight(.semibold)
                        ViewThatFits(in: .vertical) {
                            files.fixedSize(horizontal: false, vertical: true)
                            ScrollView { files }
                        }
                    }
                    .frame(width: 304).frame(maxHeight: 320).padding(14)
                }
        }

        private var files: some View {
            VStack(alignment: .leading, spacing: 12) {
                ForEach(feed.window.downloads.reversed()) { download in
                    DownloadRow(download: download, session: session) {
                        feed.dismissDownload(download)
                        open = false
                    }
                }
            }
        }
    }
#endif

private struct DownloadRow: View {
    @Environment(\.theme) private var theme
    let download: BrowserWindow.Download
    let session: RuntimeSession
    let finish: () -> Void

    var message: String {
        if !download.done {
            String(localized: "Downloading \(download.fileName)", bundle: .module)
        } else if let host = session.otherComputer {
            String(localized: "Downloaded \(download.fileName) on \(host)", bundle: .module)
        } else {
            String(localized: "Downloaded \(download.fileName)", bundle: .module)
        }
    }

    var body: some View {
        HStack(alignment: download.done ? .firstTextBaseline : .center, spacing: 9) {
            if download.done {
                Image(icon: .check).font(scaled: 10, weight: .bold).foregroundStyle(theme.colors.ready)
            } else {
                Spinner(size: 12)
            }
            VStack(alignment: .leading, spacing: 5) {
                Text(message).foregroundStyle(theme.colors.ink).lineLimit(1).truncationMode(.middle)
                    .help(Text(verbatim: download.fileName))
                #if os(macOS)
                    if let file = download.localFile(in: session) {
                        HStack(spacing: 14) {
                            Button {
                                if NSWorkspace.shared.open(file) { finish() }
                            } label: { Text("Open", bundle: .module) }
                                .accessibilityIdentifier("canvas.browser.openDownload")
                            Button {
                                NSWorkspace.shared.activateFileViewerSelecting([file])
                                finish()
                            } label: { Text("Show in Finder", bundle: .module) }
                                .accessibilityIdentifier("canvas.browser.reveal")
                        }
                        .buttonStyle(.plain).foregroundStyle(theme.colors.accentStrong)
                    }
                #endif
            }
        }
        .appTextStyle(.footnote)
    }
}

struct DownloadNotice: View {
    @Environment(\.theme) private var theme
    let download: BrowserWindow.Download
    let session: RuntimeSession
    let dismiss: () -> Void

    var body: some View {
        let row = DownloadRow(download: download, session: session, finish: dismiss)
        HStack(spacing: 9) {
            row
            RemoveKey(size: CanvasBar.close, title: String(localized: "Dismiss", bundle: .module),
                      identifier: "canvas.browser.dismissDownload", action: dismiss)
        }
        .padding(.horizontal, 12).padding(.vertical, 9)
        .raised(Radius.lg, fill: theme.colors.lifted, elevation: .floating)
        .accessibilityIdentifier("canvas.browser.download")
        .onChange(of: download, initial: true) { _, _ in
            AccessibilityNotification.Announcement(row.message).post()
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
