import Foundation
import GhosttyKit

func terminalControllerWakeupCallback(userdata: UnsafeMutableRawPointer?) {
    guard let userdata else { return }
    Unmanaged<TerminalController>.fromOpaque(userdata).takeUnretainedValue().requestTick()
}

func terminalControllerActionCallback(
    appPtr _: ghostty_app_t,
    target: ghostty_target_s,
    action: ghostty_action_s
) -> Bool {
    guard target.tag == GHOSTTY_TARGET_SURFACE,
          let surface = target.target.surface,
          let bridge = TerminalCallbackBridge.of(ghostty_surface_userdata(surface)),
          bridge.currentSession != nil
    else { return false }

    if action.tag == GHOSTTY_ACTION_MOUSE_OVER_LINK {
        // A tap moves the pointer and reads the link at once, so this one is set before the call returns.
        let over = action.action.mouse_over_link
        let link = copyTerminalBytes(over.url, length: over.len)
        if Thread.isMainThread { MainActor.assumeIsolated { bridge.hoverLink = link } }
        return false
    }
    guard let snapshot = copyTerminalAction(action) else { return false }
    Task { @MainActor in
        bridge.handleAction(snapshot)
    }
    if case .openURL = snapshot { return true }
    return false
}

func terminalControllerCloseSurfaceCallback(
    userdata _: UnsafeMutableRawPointer?,
    processAlive: Bool
) {
    TerminalDebugLog.log(.lifecycle, "callback close processAlive=\(processAlive)")
}

func terminalControllerWriteClipboardCallback(
    userdata: UnsafeMutableRawPointer?,
    clipboard _: ghostty_clipboard_e,
    contents: UnsafePointer<ghostty_clipboard_content_s>,
    contentsLen: Int,
    confirm _: Bool
) {
    guard contentsLen > 0, TerminalCallbackBridge.of(userdata)?.currentSession != nil else { return }
    let representations = (0..<contentsLen).map { index in
        let content = contents[index]
        return TerminalPasteboardContent.Representation(
            mime: String(cString: content.mime),
            data: Data(bytes: content.data, count: content.len)
        )
    }
    TerminalPasteboardContent.write(representations)
}

func terminalControllerReadClipboardCallback(
    userdata: UnsafeMutableRawPointer?,
    clipboard _: ghostty_clipboard_e,
    opaquePtr: UnsafeMutableRawPointer,
    mimeTypes: UnsafePointer<UnsafePointer<CChar>>,
    mimeTypesLen: Int,
    list _: Bool
) -> ghostty_clipboard_read_result_e {
    guard let bridge = TerminalCallbackBridge.of(userdata), bridge.currentSession != nil else {
        return GHOSTTY_CLIPBOARD_READ_UNAVAILABLE
    }
    switch ghostty_clipboard_request_type(opaquePtr) {
    case GHOSTTY_CLIPBOARD_REQUEST_PASTE:
        break
    case GHOSTTY_CLIPBOARD_REQUEST_OSC_52_READ:
        if bridge.hasFocus {
            Task { @MainActor in bridge.askToShareClipboard() }
        }
        return GHOSTTY_CLIPBOARD_READ_UNAVAILABLE
    default:
        return GHOSTTY_CLIPBOARD_READ_UNSUPPORTED
    }
    guard let surface = bridge.rawSurface else {
        return GHOSTTY_CLIPBOARD_READ_UNAVAILABLE
    }
    let string: String
    switch TerminalPasteboardContent.paste() {
    case let .text(text):
        string = text
    case .files:
        Task { @MainActor in bridge.pasteFiles(TerminalPasteboardContent.files()) }
        return GHOSTTY_CLIPBOARD_READ_UNAVAILABLE
    case let .picture(picture):
        Task { @MainActor in bridge.pastePicture(picture) }
        return GHOSTTY_CLIPBOARD_READ_UNAVAILABLE
    case nil:
        return GHOSTTY_CLIPBOARD_READ_UNAVAILABLE
    }
    guard (0..<mimeTypesLen).contains(where: { String(cString: mimeTypes[$0]) == "text/plain" }) else {
        return GHOSTTY_CLIPBOARD_READ_UNSUPPORTED
    }

    "text/plain".withCString { mime in
        string.withCString { data in
            var content = ghostty_clipboard_content_s(mime: mime, data: data, len: string.utf8.count)
            withUnsafePointer(to: &content) { contentPointer in
                var completion = ghostty_clipboard_complete_s(
                    contents: contentPointer,
                    contents_len: 1,
                    available: nil,
                    available_len: 0,
                    confirmed: false,
                    remember: false
                )
                ghostty_surface_complete_clipboard_request(surface, &completion, opaquePtr)
            }
        }
    }
    return GHOSTTY_CLIPBOARD_READ_STARTED
}

func terminalControllerConfirmReadClipboardCallback(
    userdata: UnsafeMutableRawPointer?,
    confirmation: UnsafePointer<ghostty_clipboard_confirm_s>,
    opaquePtr: UnsafeMutableRawPointer,
    request: ghostty_clipboard_request_e
) {
    guard let bridge = TerminalCallbackBridge.of(userdata), let surface = bridge.rawSurface else { return }
    guard bridge.currentSession != nil, request == GHOSTTY_CLIPBOARD_REQUEST_PASTE else {
        ghostty_surface_deny_clipboard_request(surface, opaquePtr)
        return
    }
    // Ghostty asks here, synchronously on the pasting thread, only for text that could run something:
    // a line break outside a bracketed paste, or a bracketed paste's end marker. Drops are declined; ⌘V is not.
    if Thread.isMainThread, MainActor.assumeIsolated({ bridge.declineDroppedPaste() }) {
        ghostty_surface_deny_clipboard_request(surface, opaquePtr)
        return
    }

    let value = confirmation.pointee
    var completion = ghostty_clipboard_complete_s(
        contents: value.contents,
        contents_len: value.contents_len,
        available: value.available,
        available_len: value.available_len,
        confirmed: true,
        remember: false
    )
    ghostty_surface_complete_clipboard_request(surface, &completion, opaquePtr)
}

func terminalClipboardReport(_ text: String) -> Data {
    Data("\u{1B}]52;c;\(Data(text.utf8).base64EncodedString())\u{1B}\\".utf8)
}

private func copyTerminalAction(_ action: ghostty_action_s) -> TerminalActionSnapshot? {
    switch action.tag {
    case GHOSTTY_ACTION_CELL_SIZE:
        .cellSize(
            width: action.action.cell_size.width,
            height: action.action.cell_size.height
        )
    case GHOSTTY_ACTION_OPEN_URL:
        .openURL(
            kind: TerminalOpenURLKind(action.action.open_url.kind),
            url: copyTerminalBytes(
                action.action.open_url.url,
                length: Int(exactly: action.action.open_url.len) ?? 0
            ) ?? ""
        )
    case GHOSTTY_ACTION_MOUSE_SHAPE:
        .mouseShape(action.action.mouse_shape)
    case GHOSTTY_ACTION_MOUSE_VISIBILITY:
        .mouseVisibility(visible: action.action.mouse_visibility == GHOSTTY_MOUSE_VISIBLE)
    default:
        nil
    }
}

private func copyTerminalBytes(
    _ pointer: UnsafePointer<CChar>?,
    length: Int
) -> String? {
    guard let pointer, length > 0 else { return nil }
    let bytes = UnsafeRawBufferPointer(start: pointer, count: length)
    return String(decoding: bytes, as: UTF8.self)
}
