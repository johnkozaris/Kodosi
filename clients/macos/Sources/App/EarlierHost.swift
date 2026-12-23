import Foundation
import KodosiApp
import KodosiBridge

/// What this start of the app knows of a Kodosi of another version that still runs on this Mac.
struct EarlierHost {
    fileprivate var restarted = false
    /// It refused to stop although it runs no session. It records a meeting, for example.
    fileprivate var busy = false
}

extension AppDependencies {
    func resolveStartFailure(_ failure: RuntimeStartFailure?) {
        guard let failure, failure.code == .hostOutdated else { return fail(failure) }
        stop(in: .hostOutdated(failure))
        earlierHost.busy = earlierHost.busy && failure.hostTerminals == 0
        if earlierHost.busy {
            show(String(localized: "The earlier Kodosi did not stop."))
        }
        if failure.restartsWithoutAsking, !earlierHost.restarted {
            earlierHost.restarted = true
            restartEarlierHost()
        }
    }

    func restartEarlierHost() {
        guard case let .hostOutdated(failure) = phase else { return }
        dismissProblem()
        phase = .launching
        // Only the explicit “end its sessions” action, or a request after a refusal, may force a stop.
        let force = failure.hostTerminals > 0 || earlierHost.busy
        earlierHost.busy = false
        Task { [weak self] in
            let result = await HostStopResult.stopHost(force: force)
            guard let self else { return }
            switch result {
            case .accepted, .unreachable:
                retry()
            case .refused where !force:
                // Refresh the warning if a session opened since the handshake.
                earlierHost.busy = true
                retry()
            case .refused:
                show(String(localized: "The earlier Kodosi did not stop."))
                stop(in: .hostOutdated(failure))
            case .failed:
                show(String(localized: "Kodosi could not reach the earlier Kodosi."))
                stop(in: .hostOutdated(failure))
            }
        }
    }
}
