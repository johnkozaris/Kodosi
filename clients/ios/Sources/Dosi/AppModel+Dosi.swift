import Foundation
import KodosiBridge

extension AppModel {
    func trustedDosiComputer(_ device: String) -> DosiComputer? {
        guard device != account.selfDeviceId,
              let entry = account.devices.first(where: { $0.deviceId == device && !$0.recoveryKey })
        else { return nil }
        return DosiComputer(device: entry.deviceId, name: entry.label)
    }

    func checkDosiTalkAccess() {
        guard account.isReady else { return endDosiTalk() }
        if let current = dosiTalk.computer, trustedDosiComputer(current.device) == nil {
            endDosiTalk()
        }
    }

    var dosiComputers: [DosiComputer] {
        var computers = account.computers.map { DosiComputer(device: $0.deviceId, name: $0.label) }
        for case let id? in [dosiDevice, dosi.snapshot?.last?.device] where !computers.contains(where: { $0.device == id }) {
            if let computer = trustedDosiComputer(id) {
                computers.append(computer)
            }
        }
        return computers
    }

    var dosiCanvas: RuntimeSession? {
        dosi.canvas(on: dosiComputer?.device)
    }

    func view(dosiCanvas id: String?, insteadOf old: String?) {
        if let old {
            visits.watch(old, false)
            sessions.disconnect(old)
        }
        guard let id else { return }
        visits.watch(id, true)
        let epoch = accountEpoch
        Task {
            guard inFront, accountEpoch == epoch, visits.watchingSessionId == id else { return }
            try? await sessions.open(id)
        }
    }

    func dosiAway(_ computer: DosiComputer) -> Bool {
        !account.onlineHosts.contains(computer.device)
    }

    var dosiConnected: Bool {
        account.isReady && dosi.snapshot?.shared == true && dosi.canSend
    }

    var dosiTalkComputer: DosiComputer? {
        guard dosiConnected, account.online, let computer = dosiComputer, !dosiAway(computer) else { return nil }
        return computer
    }

    func dosiTakesFiles(on computer: DosiComputer) -> Bool {
        guard let canvas = dosi.canvas(on: computer.device) else { return false }
        return canvas.isOwner && canvas.isConnected && visits.watchingSessionId == canvas.id
    }

    func talkWithDosi() {
        guard inFront, dosiTalk.available, !talkingToWindow, let computer = dosiTalkComputer else { return }
        let names = ["Dosi", "Kodosi"] + sessions.entries.filter { !$0.hidden }.map(\.name) + projects.entries.map(\.name)
        dosiTalk.begin(with: computer, names: names)
    }
}
