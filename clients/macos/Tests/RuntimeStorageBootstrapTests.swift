import Foundation
import KodosiBridge
@testable import KodosiDesktopCore
import Testing

private func canonicalTemporaryTestDirectory(_ name: String) throws -> URL {
    guard let resolved = realpath(FileManager.default.temporaryDirectory.path, nil) else {
        throw CocoaError(.fileNoSuchFile)
    }
    defer { free(resolved) }
    return URL(fileURLWithPath: String(cString: resolved), isDirectory: true)
        .appending(path: name, directoryHint: .isDirectory)
}

@Test func `a development build talks only to a backend and an issuer on this computer`() {
    func resolve(_ host: String?, _ port: String?, issuer: String? = nil) -> DebugBackendConfiguration? {
        var info: [String: Any] = [:]
        info[DebugBackendConfiguration.hostInfoKey] = host
        info[DebugBackendConfiguration.portInfoKey] = port
        info[DebugBackendConfiguration.issuerInfoKey] = issuer
        return DebugBackendConfiguration.resolve(info: info)
    }
    let local = "http://localhost:8284/realms/kodosi"
    #expect(resolve("127.0.0.1", "5180", issuer: local) == DebugBackendConfiguration(api: "http://127.0.0.1:5180", issuer: local))
    for issuer in ["https://auth.kodosi.com/realms/kodosi", "http://auth.example.com/realms/kodosi"] {
        #expect(resolve("localhost", "5180", issuer: issuer) == DebugBackendConfiguration(api: "http://localhost:5180"))
    }
    #expect(resolve("api.kodosi.com", "5180") == nil)
}

@Test func `storage bootstrap rejects unsafe roots`() {
    for candidate in [
        "",
        "relative",
        "/private/var/tmp/../tmp/kodosi",
        "/",
        "/private/var/tmp/$(BUILD_ROOT)",
        FileManager.default.homeDirectoryForCurrentUser.path,
    ] {
        #expect(throws: (any Error).self) {
            try RuntimeStorageBootstrap.validateRoot(candidate)
        }
    }
}

@Test func `storage bootstrap rejects filesystem aliases of production root`() throws {
    let parent = try canonicalTemporaryTestDirectory(
        "KodosiStorageIdentityTests-\(UUID().uuidString)",
    )
    defer { try? FileManager.default.removeItem(at: parent) }
    let production = parent.appending(path: "kodosi", directoryHint: .isDirectory)
    try FileManager.default.createDirectory(
        at: production,
        withIntermediateDirectories: true,
    )
    let alias = parent.appending(path: "KODOSI", directoryHint: .isDirectory)
    let candidate = alias.appending(path: "isolated", directoryHint: .isDirectory)

    #expect(throws: (any Error).self) {
        try RuntimeStorageBootstrap.validateRoot(
            candidate.path,
            productionHome: parent,
            productionRoot: production,
        )
    }
    #expect(!FileManager.default.fileExists(atPath: candidate.path))
}

@Test func `storage bootstrap rejects protected ancestors and child symlinks before mutation`() throws {
    let parent = try canonicalTemporaryTestDirectory("KodosiBootstrapPreflight-\(UUID().uuidString)")
    defer { try? FileManager.default.removeItem(at: parent) }
    let production = parent.appending(path: "production/kodosi")
    let home = parent.appending(path: "user")
    #expect(throws: (any Error).self) {
        try RuntimeStorageBootstrap.validateRoot(parent.appending(path: "production").path,
                                                 productionHome: home, productionRoot: production)
    }
    #expect(!FileManager.default.fileExists(atPath: parent.path))
    let root = parent.appending(path: "isolated")
    let outside = parent.appending(path: "outside")
    try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
    try FileManager.default.createDirectory(at: outside, withIntermediateDirectories: true,
                                            attributes: [.posixPermissions: 0o755])
    try FileManager.default.createSymbolicLink(at: root.appending(path: "harness-home"), withDestinationURL: outside)
    #expect(throws: (any Error).self) {
        try RuntimeStorageBootstrap.resolve(environment: [RuntimeStorageBootstrap.dataRootEnvironmentKey: root.path],
                                            installEnvironment: false)
    }
    #expect(!FileManager.default.fileExists(atPath: root.appending(path: "runtime").path))
    let permissions = try FileManager.default.attributesOfItem(atPath: outside.path)[.posixPermissions] as? NSNumber
    #expect(permissions?.intValue == 0o755)
}

@Test func `s never use the data of the person who runs them`() throws {
    let parent = URL(fileURLWithPath: "/private/var/tmp/KodosiBootstrapTests-\(UUID().uuidString)", isDirectory: true)
    defer { try? FileManager.default.removeItem(at: parent) }
    var environment = [RuntimeStorageBootstrap.xctestEnvironmentKey: "/tmp/test.xctestconfiguration"]
    #expect(throws: RuntimeStorageBootstrap.BootstrapError.missingTestDataRoot) {
        try RuntimeStorageBootstrap.resolve(environment: environment, processIdentifier: 101, installEnvironment: false)
    }
    environment[RuntimeStorageBootstrap.dataRootEnvironmentKey] = parent.path
    let bootstrap = try RuntimeStorageBootstrap.resolve(environment: environment, processIdentifier: 101, installEnvironment: false)
    #expect(bootstrap.dataRoot?.path.hasPrefix(parent.path + "/") == true)
    #expect(bootstrap.defaults is EphemeralUserDefaults)
}
