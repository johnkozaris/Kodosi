#if os(macOS)
    import AppKit
    import Foundation

    public enum ExternalOpen {
        private static let isolatedKeys = [
            "KODOSI_DATA_ROOT",
            "KODOSI_PRODUCTION_DATA_ROOT",
            "XDG_RUNTIME_DIR",
        ]

        private static let xdgHomeKeys = [
            "XDG_CONFIG_HOME",
            "XDG_DATA_HOME",
            "XDG_CACHE_HOME",
            "XDG_STATE_HOME",
        ]

        private static var isPublishableRelease: Bool {
            (Bundle.main.object(forInfoDictionaryKey: "KodosiNonPublishableBuild") as? String) == "NO"
        }

        /// The environment for other apps while this copy keeps its data apart. LaunchServices inherits `$HOME`, Cocoa finds
        /// Application Support by `pw_dir`, so they need the person's own home back.
        private static var outside: [String: String]? {
            sanitizedEnvironment(ProcessInfo.processInfo.environment,
                                 realHome: FileManager.default.homeDirectoryForCurrentUser.path(percentEncoded: false),
                                 publishableRelease: isPublishableRelease)
        }

        public static func open(_ url: URL) {
            if !openIfIsolated(url) { NSWorkspace.shared.open(url) }
        }

        public static func openIfIsolated(_ url: URL) -> Bool {
            guard let outside else { return false }
            if let target = targetArgument(for: url) {
                DispatchQueue.global(qos: .userInitiated).async { _ = runOpen(target, environment: outside) }
            }
            return true
        }

        public static func openSynchronously(_ url: URL) -> Bool {
            guard let outside else { return NSWorkspace.shared.open(url) }
            return targetArgument(for: url).map { runOpen($0, environment: outside) } ?? false
        }

        static func sanitizedEnvironment(
            _ environment: [String: String],
            realHome: String,
            publishableRelease: Bool = false,
        ) -> [String: String]? {
            guard let expectedHome = normalizePath(realHome) else { return nil }
            let hasIsolatedKodosi = environment["KODOSI_DATA_ROOT"] != nil
                || environment["KODOSI_PRODUCTION_DATA_ROOT"] != nil
            if publishableRelease, !hasIsolatedKodosi {
                return nil
            }
            let currentHome = environment["HOME"].flatMap(normalizePath)
            let homeDiffers = currentHome != expectedHome
            guard homeDiffers || hasIsolatedKodosi else {
                return nil
            }
            var clean = environment
            let isolatedPrefixes = [currentHome, environment["KODOSI_DATA_ROOT"].flatMap(normalizePath)]
                .compactMap(\.self)
                .filter { $0 != expectedHome }
            clean["HOME"] = expectedHome
            for key in isolatedKeys {
                clean.removeValue(forKey: key)
            }
            for key in xdgHomeKeys {
                if let value = clean[key].flatMap(normalizePath),
                   isolatedPrefixes.contains(where: { value == $0 || value.hasPrefix($0 + "/") })
                {
                    clean.removeValue(forKey: key)
                }
            }
            return clean
        }

        private static func normalizePath(_ raw: String) -> String? {
            guard raw.hasPrefix("/") else { return nil }
            let path = URL(fileURLWithPath: raw).standardizedFileURL.path(percentEncoded: false)
            return path.count > 1 && path.hasSuffix("/") ? String(path.dropLast()) : path
        }

        private static func targetArgument(for url: URL) -> String? {
            let target = url.isFileURL
                ? url.standardizedFileURL.path(percentEncoded: false)
                : url.absoluteString
            guard !target.isEmpty, !target.hasPrefix("-") else { return nil }
            return target
        }

        private static func runOpen(_ target: String, environment: [String: String]) -> Bool {
            let process = Process()
            process.executableURL = URL(fileURLWithPath: "/usr/bin/open")
            process.arguments = [target]
            process.environment = environment
            process.standardOutput = FileHandle.nullDevice
            process.standardError = FileHandle.nullDevice
            do {
                try process.run()
            } catch {
                return false
            }
            process.waitUntilExit()
            return process.terminationStatus == 0
        }
    }
#else
    import UIKit

    @MainActor
    public enum ExternalOpen {
        public static func open(_ url: URL) {
            UIApplication.shared.open(url)
        }
    }
#endif
