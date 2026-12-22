import KodosiBridge
import SwiftUI

struct AgentProse: View {
    @Environment(\.theme) private var theme
    @Environment(\.onScreen) private var onScreen
    @Environment(\.proseFolder) private var folder
    @Environment(\.proseShown) private var shown
    @Environment(\.measuresProseBlocks) private var measuresBlocks
    let text: String
    let live: Bool
    var writing: ChatWriting?
    @State private var reading = ProseReading()

    var body: some View {
        let words = ProseReading.Words(text: text, folder: folder, shown: shown)
        let written = live ? writing : nil
        let blocks = if let written {
            reading.written.rows(of: written, folder: folder, shown: shown)
        } else {
            reading.blocks(of: words, cacheable: !live)
        }
        let rows = Group {
            ProseRows(blocks: blocks, live: live, ink: written == nil ? nil : reading.written)
            if live, let last = blocks.last, !last.holdsCursor {
                CursorBlock(width: 6, height: 14, blink: .typing).padding(.top, 8).transition(.opacity)
            }
        }
        Group {
            if measuresBlocks {
                VStack(alignment: .leading, spacing: 0) { rows }
            } else {
                LazyVStack(alignment: .leading, spacing: 0) { rows }
            }
        }
        .animation(theme.motion.fade, value: live)
        .onChange(of: written == nil ? nil : onScreen, initial: true) { _, visible in
            if let visible {
                reading.written.setVisible(visible)
            }
        }
        .onChange(of: words, initial: true) { _, next in
            if written == nil {
                reading.read(next, cacheable: !live)
            }
        }
        .onChange(of: written == nil) { _, done in
            if done {
                reading.written.stop()
                reading.read(words, cacheable: !live)
            }
        }
        .onChange(of: live) { _, nowLive in
            if !nowLive {
                reading.read(words, cacheable: true)
            }
        }
        .onAppear {
            if let written {
                reading.written.resume(of: written, folder: folder, shown: shown)
            } else {
                reading.read(words, cacheable: !live)
            }
        }
        .onDisappear { reading.stop() }
    }
}

struct AgentLines: View {
    @Environment(\.theme) private var theme
    @Environment(\.proseFolder) private var folder
    @Environment(\.proseShown) private var shown
    let text: String
    @State private var reading = ProseReading()

    var body: some View {
        let words = ProseReading.Words(text: text, folder: folder, shown: shown)
        Text(reading.blocks(of: words, cacheable: false).lines(code: theme.colors.ink.opacity(0.08)))
            .tint(theme.colors.accentStrong)
            .onChange(of: words, initial: true) { _, next in reading.read(next, cacheable: false) }
            .onAppear { reading.read(words, cacheable: false) }
            .onDisappear { reading.stop() }
    }
}

struct LiveLines: View {
    @Environment(\.onScreen) private var onScreen
    @Environment(\.proseFolder) private var folder
    @Environment(\.proseShown) private var shown
    let writing: ChatWriting
    @State private var reading = LiveReading()

    var body: some View {
        let _ = reading.rows(of: writing, folder: folder, shown: shown)
        LiveText(reading: reading, part: .lines, look: .thought)
            .onChange(of: onScreen, initial: true) { _, visible in reading.setVisible(visible) }
            .onAppear { reading.resume(of: writing, folder: folder, shown: shown) }
            .onDisappear { reading.stop() }
    }
}

@MainActor @Observable
final class ProseReading {
    struct Words: Hashable, Sendable {
        let text: String
        let folder: String?
        let shown: [String]

        func parse() -> [ProseBlock] {
            ProseBlock.blocks(of: text, folder: folder, shown: shown)
        }
    }

    private static let long = 16384
    private static let cacheLimit = 64
    private static var cache: [Words: [ProseBlock]] = [:]
    private static var order: [Words] = []

    @ObservationIgnored private var live: LiveReading?
    @ObservationIgnored private var last: (words: Words, blocks: [ProseBlock])?
    @ObservationIgnored private var pending: (words: Words, cacheable: Bool)?
    @ObservationIgnored private var worker: Task<Void, Never>?
    @ObservationIgnored private var generation = 0
    private var readings = 0

    func blocks(of words: Words, cacheable: Bool) -> [ProseBlock] {
        _ = readings
        if let last, last.words == words {
            return last.blocks
        }
        if let cached = Self.cached(words) {
            last = (words, cached)
            return cached
        }
        if let last, words.text.utf8.count > Self.long {
            return last.blocks
        }
        let blocks = words.parse()
        last = (words, blocks)
        if cacheable {
            Self.remember(words, blocks: blocks)
        }
        return blocks
    }

    func read(_ words: Words, cacheable: Bool) {
        if last?.words == words {
            pending = nil
            if cacheable, let blocks = last?.blocks {
                Self.remember(words, blocks: blocks)
            }
            return
        }
        if let cached = Self.cached(words) {
            pending = nil
            last = (words, cached)
            readings += 1
            return
        }
        pending = (words, cacheable)
        guard worker == nil else { return }
        let mine = generation
        worker = Task(priority: .userInitiated) { [weak self] in
            await self?.drain(mine)
        }
    }

    var written: LiveReading {
        if let live {
            return live
        }
        let made = LiveReading()
        live = made
        return made
    }

    func stop() {
        generation &+= 1
        pending = nil
        worker?.cancel()
        worker = nil
        live?.stop()
    }

    private func drain(_ mine: Int) async {
        defer {
            if generation == mine {
                worker = nil
            }
        }
        while generation == mine, let next = pending {
            pending = nil
            let blocks = await Self.parseOffMain(next.words)
            guard generation == mine else { return }
            last = (next.words, blocks)
            if next.cacheable {
                Self.remember(next.words, blocks: blocks)
            }
            readings += 1
        }
    }

    private static func cached(_ words: Words) -> [ProseBlock]? {
        guard let blocks = cache[words] else { return nil }
        if order.last != words, let index = order.firstIndex(of: words) {
            order.remove(at: index)
            order.append(words)
        }
        return blocks
    }

    private static func remember(_ words: Words, blocks: [ProseBlock]) {
        if cache.updateValue(blocks, forKey: words) == nil {
            order.append(words)
            if order.count > cacheLimit {
                cache.removeValue(forKey: order.removeFirst())
            }
        }
    }

    @concurrent
    private static func parseOffMain(_ words: Words) async -> [ProseBlock] {
        words.parse()
    }
}
