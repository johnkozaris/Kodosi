#if os(iOS)
import UIKit
import UniformTypeIdentifiers

extension UITerminalView: UIDropInteractionDelegate {
    public func dropInteraction(_: UIDropInteraction, canHandle session: any UIDropSession) -> Bool {
        takesDrops && session.hasItemsConforming(toTypeIdentifiers: [UTType.data.identifier])
    }

    public func dropInteraction(_: UIDropInteraction, sessionDidUpdate _: any UIDropSession) -> UIDropProposal {
        UIDropProposal(operation: takesDrops ? .copy : .forbidden)
    }

    public func dropInteraction(_: UIDropInteraction, performDrop session: any UIDropSession) {
        guard takesDrops else { return }
        delegate?.terminalDidPasteFiles(session.items.map(\.itemProvider))
    }
}
#endif
