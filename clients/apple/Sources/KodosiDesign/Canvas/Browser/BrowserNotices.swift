import KodosiBridge
import SwiftUI
import UniformTypeIdentifiers
#if os(macOS)
    import AppKit
#endif

#if os(macOS)
    struct BrowserDownloads: View {
        @Environment(\.theme) private var theme
        let feed: BrowserFeed
        let session: RuntimeSession
        @State private var open = false

        var body: some View {
            IconButton(title: "Downloads", bundle: .module, symbol: .download, identifier: "canvas.browser.downloads",
                       size: CanvasBar.key, open: open)
            {
                open.toggle()
            }
            // What the list shows is no news.
            .onChange(of: open) { feed.dismissDownload() }
            .kodosiPopover(isPresented: $open, alignment: .trailing) {
                VStack(alignment: .leading, spacing: 10) {
                    HStack(spacing: 6) {
                        Text("Downloads", bundle: .module).fontWeight(.semibold)
                        if let host = session.otherComputer {
                            Text(verbatim: host).foregroundStyle(theme.colors.inkMuted)
                        }
                    }
                    .appTextStyle(.subhead)
                    ViewThatFits(in: .vertical) {
                        files.fixedSize(horizontal: false, vertical: true)
                        ScrollView { files }
                    }
                }
                .frame(width: 304, alignment: .leading).frame(maxHeight: 320).padding(14)
            }
        }

        private var files: some View {
            VStack(alignment: .leading, spacing: 12) {
                ForEach(feed.window.downloads.reversed()) { download in
                    DownloadRow(words: download.fileName, download: download, feed: feed, session: session) { open = false }
                }
            }
        }
    }
#endif

private struct DownloadRow: View {
    @Environment(\.theme) private var theme
    let words: String
    let download: BrowserWindow.Download
    let feed: BrowserFeed
    let session: RuntimeSession
    let finish: () -> Void

    var body: some View {
        HStack(alignment: download.done ? .firstTextBaseline : .center, spacing: 9) {
            if download.done {
                Image(icon: .check).font(scaled: 10, weight: .bold).foregroundStyle(theme.colors.ready)
            } else {
                Spinner(size: 12)
            }
            VStack(alignment: .leading, spacing: 5) {
                Text(words).foregroundStyle(theme.colors.ink).lineLimit(1).truncationMode(.middle)
                    .help(Text(verbatim: download.fileName))
                #if os(macOS)
                    if let file = download.localFile(in: session) {
                        HStack(spacing: 14) {
                            Button {
                                do {
                                    try NativeFiles.open(file.path)
                                    finish()
                                } catch {
                                    feed.report(error)
                                }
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
    let feed: BrowserFeed
    let session: RuntimeSession

    private var message: String {
        if !download.done {
            String(localized: "Downloading \(download.fileName)", bundle: .module)
        } else if let host = session.otherComputer {
            String(localized: "Downloaded \(download.fileName) on \(host)", bundle: .module)
        } else {
            String(localized: "Downloaded \(download.fileName)", bundle: .module)
        }
    }

    var body: some View {
        HStack(spacing: 9) {
            DownloadRow(words: message, download: download, feed: feed, session: session, finish: feed.dismissDownload)
            RemoveKey(size: CanvasBar.close, title: String(localized: "Dismiss", bundle: .module),
                      identifier: "canvas.browser.dismissDownload", action: feed.dismissDownload)
        }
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
