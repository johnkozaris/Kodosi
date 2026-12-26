import KodosiBridge
import SwiftUI

/// The page itself, or what stands in its place, with everything that lies over it.
struct BrowserPage: View {
    @Environment(\.theme) private var theme
    @Environment(\.onScreen) private var onScreen
    @Environment(\.scenePhase) private var scenePhase
    let browser: CanvasBrowser
    let feed: BrowserFeed
    let session: RuntimeSession
    let blank: Bool
    let loading: Bool?
    let typing: Bool
    let ask: CanvasAsk?
    @Binding var keyRequest: Int
    @Binding var writes: Bool
    @State private var tries = 0
    @State private var soundHint = false
    @FocusState private var answering: Bool

    private struct Wake: Equatable {
        let asleep: Bool
        let onScreen: Bool
    }

    var body: some View {
        let showing = feed.showing
        let pictured = showing == .live || showing == .resting
        ZStack {
            theme.colors.terminal
            picture(showing, pictured: pictured)
            cover(showing, pictured: pictured)
            if soundHint, feed.waitingForSound {
                SoundHint()
            }
            if onScreen, showing == .live || feed.window.dialog != nil {
                BrowserPartsLayer(feed: feed, answering: $answering, ask: ask)
            }
        }
        .overlay(alignment: .topTrailing) {
            if onScreen, showing == .live, let download = feed.download {
                DownloadNotice(download: download, session: session) { feed.dismissDownload(download) }
                    .padding(12)
            }
        }
        .animation(theme.motion.fade, value: showing)
        .watches(feed, runs: browser.problem == nil && onScreen, tries: $tries)
        .task(id: Wake(asleep: browser.state == .asleep, onScreen: onScreen)) {
            if browser.state == .asleep, browser.problem == nil, onScreen {
                await feed.wakeIfAsleep()
            }
        }
        .background {
            if onScreen, let chooser = feed.window.chooser {
                BrowserFilePicker(feed: feed, chooser: chooser)
                    .id(chooser.id)
            }
        }
        .animation(theme.motion.fade, value: soundHint)
        .onChange(of: onScreen) { _, visible in
            if !visible {
                feed.mute()
            }
        }
        .onChange(of: scenePhase) { _, phase in
            if phase == .background {
                feed.mute()
            } else if phase == .active, onScreen {
                feed.requestMissingPicture()
            }
        }
        .task(id: feed.waitingForSound) {
            soundHint = false
            guard feed.waitingForSound else { return }
            try? await Task.sleep(for: .seconds(1))
            guard !Task.isCancelled, feed.waitingForSound else { return }
            soundHint = true
            try? await Task.sleep(for: .seconds(4))
            if !Task.isCancelled {
                soundHint = false
            }
        }
        .onChange(of: feed.window.dialog?.id) {
            if answering {
                keyRequest += 1
            }
        }
    }

    @ContentBuilder
    private func picture(_ showing: VideoShowing, pictured: Bool) -> some View {
        if onScreen || pictured {
            BrowserPicture(feed: feed, shows: pictured && !blank, resting: showing == .resting)
        }
        if onScreen, pictured, browser.state == .awake {
            BrowserInputArea(feed: feed, typing: typing, keyRequest: keyRequest, writes: $writes, ask: ask)
                .allowsHitTesting(feed.window.dialog == nil)
        }
        if onScreen, showing == .live {
            BrowserPointersLayer(feed: feed)
            AgentHighlightLayer(browser: browser, feed: feed)
            AgentPointerLayer(browser: browser, feed: feed)
        }
    }

    /// What a person sees while there is no page to show.
    @ContentBuilder
    private func cover(_ showing: VideoShowing, pictured: Bool) -> some View {
        if !showing.speaks, blank, loading == false, browser.state == .awake {
            Image(icon: .browserA).font(.system(size: 34, weight: .light))
                .foregroundStyle(theme.colors.inkFaint.opacity(0.6))
                .allowsHitTesting(false)
                .transition(.opacity)
        } else if !onScreen, !showing.speaks {
            if !pictured {
                SessionStateCard(symbol: .eyeOff, title: String(localized: "Viewing paused", bundle: .module))
                    .accessibilityIdentifier("canvas.browser.paused")
            }
        } else if !showing.speaks, browser.state == .starting, let getting = browser.getting {
            GettingBrowser(percent: getting).transition(.opacity)
        } else {
            VideoCover(showing: showing, computer: session.hostLabel, failed: String(localized: "Can't show the page", bundle: .module),
                       failure: feed.failure ?? feed.problem, identifier: "canvas.browser")
            {
                tries += 1
                Task { await feed.wake() }
            }
        }
    }
}

/// A page plays, but this device hears nothing of it.
private struct SoundHint: View {
    @Environment(\.theme) private var theme

    var body: some View {
        Text("If there’s no sound, pause the video and play it again.", bundle: .module)
            .appTextStyle(.footnote).foregroundStyle(theme.colors.ink)
            .multilineTextAlignment(.center)
            .padding(.horizontal, 16).padding(.vertical, 9)
            .raisedCapsule(fill: theme.colors.lifted, elevation: .floating)
            .frame(maxHeight: .infinity, alignment: .top)
            .padding(12).allowsHitTesting(false)
            .transition(.opacity)
    }
}
