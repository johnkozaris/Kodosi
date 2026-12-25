import KodosiBridge

nonisolated struct ProviderConfiguration: Decodable, Sendable {
    nonisolated struct File: Decodable, Identifiable, Sendable {
        let label: String
        let path: String
        let exists: Bool
        let editable: Bool
        var id: String {
            path
        }
    }

    let executable: String?
    let files: [File]
    let message: String?
}

extension CommandSink {
    /// The files that an agent takes its settings from, everywhere or in one folder.
    func configuration(of provider: Provider, in folder: String?) async throws -> ProviderConfiguration {
        try await request("provider.inspect", [
            "provider": .string(provider.rawValue), "workingDirectory": folder.map(JSONValue.string),
        ]).value("result")
    }
}
