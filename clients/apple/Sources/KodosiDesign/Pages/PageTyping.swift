import Foundation
import Observation
import WebKit

/// Whether the person writes in a page of the canvas now. Every app runs the one script of clients/assets/canvas for it.
@MainActor
@Observable
final class PageTyping: NSObject, WKScriptMessageHandler {
    private static let script = "var tellTyping = (types) => webkit.messageHandlers.typing.postMessage(types);\n" + CanvasFrame.script("typing")

    private(set) var on = false

    func watch(_ controller: WKUserContentController) {
        let world = WKContentWorld.world(name: CanvasFrame.world)
        controller.addUserScript(WKUserScript(source: Self.script, injectionTime: .atDocumentEnd, forMainFrameOnly: true, in: world))
        controller.add(self, contentWorld: world, name: "typing")
    }

    func userContentController(_: WKUserContentController, didReceive message: WKScriptMessage) {
        on = message.body as? Bool == true
    }
}
