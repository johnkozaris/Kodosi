import Foundation
import KodosiBridge

@MainActor
final class ResizeDeliveryState {
    private var latest: TerminalResizeIdentity?
    private var pendingUntil: SuspendingClock.Instant?

    func begin(_ request: TerminalResizeIdentity) -> Bool {
        let now = SuspendingClock.now
        if let latest, latest.hasSameTarget(as: request),
           pendingUntil.map({ now < $0 }) ?? true
        {
            return false
        }
        latest = request
        pendingUntil = now + .seconds(5)
        return true
    }

    func apply(_ result: TerminalResizeIdentity) -> Bool {
        guard pendingUntil != nil, latest == result else { return false }
        pendingUntil = nil
        return true
    }

    @discardableResult
    func reject(_ result: TerminalResizeIdentity) -> Bool {
        guard pendingUntil != nil, latest == result else { return false }
        reset()
        return true
    }

    func reset() {
        pendingUntil = nil
        latest = nil
    }
}

/// The size that a view asks for. The runtime repeats it in its answer.
struct TerminalResizeIdentity: Equatable {
    let requestId: String
    let expectedRuntimeIncarnationId: String
    let subscriptionId: String
    let subscriptionGeneration: UInt64
    let surfaceGeneration: UInt64
    let cols: UInt16
    let rows: UInt16
    let widthPixels: UInt32
    let heightPixels: UInt32
    let cellWidthPixels: UInt32
    let cellHeightPixels: UInt32

    func fields(sessionId: String) -> JSONValue {
        [
            "sessionId": .string(sessionId), "requestId": .string(requestId),
            "expectedRuntimeIncarnationId": .string(expectedRuntimeIncarnationId),
            "subscriptionId": .string(subscriptionId), "subscriptionGeneration": .uint(subscriptionGeneration),
            "surfaceGeneration": .uint(surfaceGeneration), "cols": .uint(UInt64(cols)), "rows": .uint(UInt64(rows)),
            "widthPixels": .uint(UInt64(widthPixels)), "heightPixels": .uint(UInt64(heightPixels)),
            "cellWidthPixels": .uint(UInt64(cellWidthPixels)), "cellHeightPixels": .uint(UInt64(cellHeightPixels)),
        ]
    }

    func hasSameTarget(as other: Self) -> Bool {
        expectedRuntimeIncarnationId == other.expectedRuntimeIncarnationId &&
            subscriptionId == other.subscriptionId && subscriptionGeneration == other.subscriptionGeneration &&
            surfaceGeneration == other.surfaceGeneration && cols == other.cols && rows == other.rows &&
            widthPixels == other.widthPixels && heightPixels == other.heightPixels &&
            cellWidthPixels == other.cellWidthPixels && cellHeightPixels == other.cellHeightPixels
    }
}
