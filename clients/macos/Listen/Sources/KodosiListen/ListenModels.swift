import CoreML
import FluidAudio
import Foundation

package struct ListenModels: @unchecked Sendable {
    private static let versions = [
        Repo.nemotron3Diarization.remotePath: "25a90f97f254428d4b30374b76af9c74fdee8327",
        Repo.parakeetUltra.remotePath: "95eaa59a39d4394f047a4dc5cce480388a60d1b6",
    ]
    private static let pinRevisions: Void = ModelRegistry.revisionOverrides.merge(versions) { _, pinned in pinned }
    private static let wordsBytes: Int64 = 633_000_000
    private static let speakersBytes: Int64 = 200_000_000
    private static let systemShare = 0.5

    static let speakersConfig = Nemotron3Config.fast
    private static let speakersFile = "\(speakersConfig.hubSubdirectory)/\(speakersConfig.modelFileName)"

    /// One listening session owns the speaker model and its prediction buffers.
    let speakers: Nemotron3Models
    let words: AsrModels?

    package static func size(for language: Locale.Language) -> Int64 {
        speakersBytes + (usesParakeet(language) ? wordsBytes : 0)
    }

    package static func ready(in folder: URL, language: Locale.Language) async -> Bool {
        let speakers = folder.appending(path: Repo.nemotron3Diarization.folderName)
        let files = [ModelNames.Nemotron3.silenceEmbeddingFile, "\(speakersFile)/coremldata.bin", "\(speakersFile)/weights/weight.bin"]
        guard current(.nemotron3Diarization, in: folder),
              files.allSatisfy({ FileManager.default.fileExists(atPath: speakers.appending(path: $0).path) }) else { return false }
        if usesParakeet(language) {
            return current(.parakeetUltra, in: folder) && AsrModels.modelsExist(at: wordsFolder(in: folder), version: .ultra)
        }
        return await AppleRecognizer.installed(language)
    }

    package static func load(in folder: URL, language: Locale.Language, progress: @escaping @Sendable (Double) -> Void) async throws -> ListenModels {
        _ = pinRevisions
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        let parakeet = usesParakeet(language)
        let wordsShare = Double(wordsBytes) / Double(wordsBytes + speakersBytes)
        let words = try await parakeet ? loadWords(in: folder) { progress($0 * wordsShare) } : nil
        let (from, to) = parakeet ? (wordsShare, 1.0) : (0, systemShare)
        let models = try await ModelHub.loadWithRecovery(
            .nemotron3Diarization, directory: folder,
            requiredFiles: [speakersFile, ModelNames.Nemotron3.silenceEmbeddingFile],
            variant: speakersFile,
            config: DownloadConfig(maxTotalBytes: speakersBytes),
            progressHandler: { progress(from + downloaded($0) * (to - from)) },
        ) {
            var config = speakersConfig
            config.modelFileName = speakersFile
            let speakers = try await Nemotron3Models.load(config: config, directory: folder.appending(path: Repo.nemotron3Diarization.folderName))
            return ListenModels(speakers: speakers, words: words)
        }
        if !parakeet {
            try await AppleRecognizer.install(language) { share in progress(systemShare + share * (1 - systemShare)) }
        }
        progress(1)
        return models
    }

    private static func loadWords(in folder: URL, progress: @escaping @Sendable (Double) -> Void) async throws -> AsrModels {
        try await ModelHub.loadWithRecovery(
            .parakeetUltra, directory: folder,
            requiredFiles: ModelNames.ASR.requiredModelsV3().union([ModelNames.ASR.vocabularyFile]),
            config: DownloadConfig(maxTotalBytes: wordsBytes),
            progressHandler: { progress(downloaded($0)) },
        ) {
            try AsrModels.loadLocal(from: wordsFolder(in: folder), version: .ultra)
        }
    }

    /// FluidAudio reserves the second half for compilation. loadWithRecovery only reports downloads.
    private static func downloaded(_ step: DownloadProgress) -> Double {
        min(1, step.fractionCompleted * 2)
    }

    private static func current(_ repo: Repo, in folder: URL) -> Bool {
        let marker = folder.appending(path: repo.folderName).appending(path: ".fluidaudio-revision")
        guard let revision = try? String(contentsOf: marker, encoding: .utf8) else { return false }
        return revision.trimmingCharacters(in: .whitespacesAndNewlines) == versions[repo.remotePath]
    }

    private static func wordsFolder(in folder: URL) -> URL {
        folder.appending(path: Repo.parakeetUltra.folderName)
    }

    private static let parakeet: Set<String> = ["en", "de", "fr", "es", "it", "pt", "nl", "pl", "ru"]

    static func usesParakeet(_ language: Locale.Language) -> Bool {
        language.languageCode.map { parakeet.contains($0.identifier) } ?? false
    }
}
