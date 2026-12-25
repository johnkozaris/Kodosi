import Foundation
import KodosiListen
import Network
import Observation

/// The speech models on this Mac, for the language that the person records in.
@MainActor
@Observable
final class SpeechModels {
    /// Whether they are here. Nil while nobody has looked.
    private(set) var ready: Bool?
    /// How much of them came, while they come.
    private(set) var downloading: Double?
    private(set) var failure: (message: String, retryable: Bool)?
    var language: String {
        didSet {
            guard language != oldValue else { return }
            defaults.set(language, forKey: Self.languageKey)
            ready = nil
            failure = nil
        }
    }

    @ObservationIgnored private let folder: URL
    @ObservationIgnored private let defaults: UserDefaults
    @ObservationIgnored private var download: (language: String, task: Task<ListenModels, any Error>)?
    @ObservationIgnored private let network = NWPathMonitor()
    /// The connection costs money or has a limit.
    @ObservationIgnored private var thrifty = false

    private static let languageKey = "listen.language"

    init(folder: URL, defaults: UserDefaults) {
        self.folder = folder
        self.defaults = defaults
        language = defaults.string(forKey: Self.languageKey) ?? Self.languages.first ?? "en"
        network.pathUpdateHandler = { [weak self] path in
            MainActor.assumeIsolated { self?.thrifty = path.isExpensive || path.isConstrained }
        }
        network.start(queue: .main)
    }

    isolated deinit {
        network.cancel()
    }

    static var languages: [String] {
        var codes: [String] = []
        for identifier in Locale.preferredLanguages + ["en"] {
            let language = Locale.Language(identifier: identifier)
            guard let code = language.languageCode?.identifier else { continue }
            let named = language.script.map { "\(code)-\($0.identifier)" } ?? code
            if !codes.contains(named) {
                codes.append(named)
            }
        }
        return codes
    }

    var size: String {
        let locale = Locale.Language(identifier: download?.language ?? language)
        return ByteCountFormatter.string(fromByteCount: ListenModels.size(for: locale), countStyle: .file)
    }

    /// Gets them before the person starts to record. It waits for the person when the connection costs something.
    func prepare(retry: Bool = false) async {
        if let download {
            guard download.language != language else { return }
            _ = await download.task.result
        }
        let chosen = language
        let here = await ListenModels.ready(in: folder, language: Locale.Language(identifier: chosen))
        guard !Task.isCancelled, chosen == language else { return }
        ready = here
        if here { failure = nil }
        guard !here, download == nil, downloading == nil, !thrifty || retry,
              failure == nil || (retry && failure?.retryable == true) else { return }
        failure = nil
        let task = Task {
            defer { download = nil }
            return try await fetch(chosen)
        }
        download = (chosen, task)
        guard case let .failure(error) = await task.result, chosen == language else { return }
        failure = if case .languageUnsupported = error as? ListenFailure {
            (error.localizedDescription, false)
        } else {
            (String(localized: "Could not prepare the speech models."), true)
        }
    }

    /// The models for a recording that starts now, also when they still have to come.
    func load(for chosen: String) async throws -> ListenModels {
        if let download {
            if download.language == chosen { return try await download.task.value }
            _ = await download.task.result
            try Task.checkCancellation()
        }
        return try await fetch(chosen)
    }

    private func fetch(_ chosen: String) async throws -> ListenModels {
        let locale = Locale.Language(identifier: chosen)
        if await !ListenModels.ready(in: folder, language: locale) { downloading = 0 }
        defer { downloading = nil }
        let models = try await ListenModels.load(in: folder, language: locale) { [weak self] share in
            Task { @MainActor in
                if self?.downloading != nil { self?.downloading = share }
            }
        }
        if chosen == language { ready = true }
        return models
    }
}
