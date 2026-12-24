import Foundation
import KodosiBridge
import KodosiLinks

enum DeviceNotice: Equatable {
    case reset(DeviceReset)
    case requests([String])
    case approvalNeeded
    case approvalWaiting
}

extension AppDependencies {
    var deviceNotice: DeviceNotice? {
        guard !signInPresented, workbench.section != .settings || workbench.settingsSection != .account else { return nil }
        if account.isReady {
            if let reset = account.otherDeviceReset, workbench.dismissed.reset != reset.resetId {
                return .reset(reset)
            }
            let waiting = account.deviceRequests.filter { !workbench.dismissed.deviceRequests.contains($0.id) }
            return waiting.isEmpty ? nil : .requests(waiting.map(\.deviceLabel))
        }
        guard account.state.isUntrusted, !workbench.dismissed.approval else { return nil }
        return account.state.step == .showingCode ? .approvalWaiting : .approvalNeeded
    }

    func openDeviceNotice() {
        workbench.showAccount(focusingCode: account.isReady)
    }

    func dismissDeviceNotice() {
        if account.isReady {
            workbench.dismissed.reset = account.otherDeviceReset?.resetId
            workbench.dismissed.deviceRequests = Set(account.deviceRequests.map(\.id))
        } else {
            workbench.dismissed.approval = true
        }
    }

    var signInPrompt: String? {
        switch account.state.step {
        case .restoring, .finishing: String(localized: "Signing in…")
        case .signedOut: String(localized: "Sign in")
        case .opening, .browser: String(localized: "Continue signing in")
        case .ready: nil
        default: String(localized: "Trust this Mac")
        }
    }

    func beginSignIn() {
        signInPresented = true
        account.signIn()
    }

    func openSignInPage() {
        if let page = account.signInPage { ExternalOpen.open(page) }
    }

    func cancelSignIn() {
        account.cancelSignIn()
        dismissSignIn()
    }

    func dismissSignIn() {
        signInPresented = false
    }
}
