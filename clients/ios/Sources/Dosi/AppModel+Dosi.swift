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
        // Dosi hears a person's voice, so a computer counts only while the list of devices trusts it.
        guard dosi.status.on else { return [] }
        var computers = dosi.canvases.compactMap { $0.hostDeviceId.flatMap(trustedDosiComputer) }
        if let computer = dosiComputer, !computers.contains(where: { $0.device == computer.device }) {
            computers.append(computer)
        }
        return computers
    }

    var dosiCanvas: RuntimeSession? {
        dosi.canvas(on: dosiComputer?.device)
    }

    func dosiAway(_ computer: DosiComputer) -> Bool {
        power[computer.device]?.online != true
    }

    var dosiTalkComputer: DosiComputer? {
        guard dosi.status.takesMessages, account.online, let computer = dosiComputer, !dosiAway(computer) else { return nil }
        return computer
    }

    func dosiTakesFiles(on computer: DosiComputer) -> Bool {
        guard let canvas = dosi.canvas(on: computer.device) else { return false }
        return canvas.isOwner && canvas.isConnected && viewedDosiCanvas == canvas.id
    }

    func talkWithDosi() {
        guard inFront, dosiTalk.available, !talkingToWindow, let computer = dosiTalkComputer else { return }
        let names = ["Dosi", "Kodosi"] + sessions.shown.map(\.name) + projects.entries.map(\.name)
        dosiTalk.begin(with: computer, names: names)
    }
}
