import Foundation
import GhosttyKit

@MainActor
public final class TerminalSurface {
    private var surface: ghostty_surface_t?

    init(_ surface: ghostty_surface_t) {
        self.surface = surface
    }

    var rawValue: ghostty_surface_t? {
        surface
    }

    @discardableResult
    func sendKeyEvent(_ event: ghostty_input_key_s) -> Bool {
        guard let surface else { return false }
        return ghostty_surface_key(surface, event)
    }

    @discardableResult
    func sendText(_ text: String) -> Bool {
        guard let surface else { return false }
        text.withCString { cStr in
            ghostty_surface_text(surface, cStr, UInt(text.utf8.count))
        }
        return true
    }

    func pasteText(_ text: String) {
        guard let surface else { return }
        text.withCString { cStr in
            ghostty_surface_paste_text(surface, cStr, UInt(text.utf8.count))
        }
    }

    @discardableResult
    func sendMouseButton(
        state: ghostty_input_mouse_state_e,
        button: ghostty_input_mouse_button_e,
        mods: ghostty_input_mods_e
    ) -> Bool {
        guard let surface else { return false }
        return ghostty_surface_mouse_button(surface, state, button, mods)
    }

    func sendMousePos(x: Double, y: Double, mods: ghostty_input_mods_e) {
        guard let surface else { return }
        ghostty_surface_mouse_pos(surface, x, y, mods)
    }

    func sendMouseScroll(x: Double, y: Double, mods: ghostty_input_scroll_mods_t) {
        guard let surface else { return }
        ghostty_surface_mouse_scroll(surface, x, y, mods)
    }

    func preedit(_ text: String) {
        guard let surface else { return }
        text.withCString { cStr in
            ghostty_surface_preedit(surface, cStr, UInt(text.utf8.count))
        }
    }

    @discardableResult
    func performBindingAction(_ action: String) -> Bool {
        guard let surface else { return false }
        return action.withCString { cStr in
            ghostty_surface_binding_action(surface, cStr, UInt(action.utf8.count))
        }
    }

    func setSize(width: UInt32, height: UInt32) {
        guard let surface else {
            TerminalDebugLog.log(.metrics, "surface setSize ignored: missing surface")
            return
        }
        TerminalDebugLog.log(.metrics, "surface setSize \(width)x\(height)")
        ghostty_surface_set_size(surface, width, height)
    }

    func setContentScale(x: Double, y: Double) {
        guard let surface else {
            TerminalDebugLog.log(.metrics, "surface contentScale ignored: missing surface")
            return
        }
        TerminalDebugLog.log(
            .metrics,
            "surface contentScale x=\(String(format: "%.2f", x)) y=\(String(format: "%.2f", y))"
        )
        ghostty_surface_set_content_scale(surface, x, y)
    }

    func setDisplayID(_ displayID: UInt32) {
        guard displayID != 0 else {
            TerminalDebugLog.log(.lifecycle, "surface display ID ignored: zero")
            return
        }
        guard let surface else {
            TerminalDebugLog.log(.lifecycle, "surface display ID ignored: missing surface")
            return
        }
        TerminalDebugLog.log(.lifecycle, "surface display ID=\(displayID)")
        ghostty_surface_set_display_id(surface, displayID)
    }

    func setFocus(_ focused: Bool) {
        guard let surface else { return }
        TerminalDebugLog.log(.lifecycle, "surface focus=\(focused)")
        ghostty_surface_set_focus(surface, focused)
    }

    func setColorScheme(_ scheme: ghostty_color_scheme_e) {
        guard let surface else { return }
        TerminalDebugLog.log(.lifecycle, "surface colorScheme=\(scheme.rawValue)")
        ghostty_surface_set_color_scheme(surface, scheme)
    }

    func setOcclusion(_ visible: Bool) {
        guard let surface else { return }
        TerminalDebugLog.log(.lifecycle, "surface occlusion visible=\(visible)")
        ghostty_surface_set_occlusion(surface, visible)
    }

    func size() -> TerminalGridMetrics? {
        guard let surface else {
            TerminalDebugLog.log(.metrics, "surface size query ignored: missing surface")
            return nil
        }
        let metrics = TerminalGridMetrics(ghostty_surface_size(surface))
        TerminalDebugLog.log(.metrics, "surface size \(metrics.debugSummary)")
        return metrics
    }

    func hasSelection() -> Bool {
        guard let surface else { return false }
        return ghostty_surface_has_selection(surface)
    }

    func imePoint() -> (x: Double, y: Double, width: Double, height: Double) {
        var x: Double = 0
        var y: Double = 0
        var w: Double = 0
        var h: Double = 0
        if let surface {
            ghostty_surface_ime_point(surface, &x, &y, &w, &h)
        }
        return (x, y, w, h)
    }

    var isMouseCaptured: Bool {
        guard let surface else { return false }
        return ghostty_surface_mouse_captured(surface)
    }

    func detach() {
        surface = nil
    }
}
