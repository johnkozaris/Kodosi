use crate::bus;

const PORTAL: &str = "org.freedesktop.portal.Desktop";
const PORTAL_PATH: &str = "/org/freedesktop/portal/desktop";
const SCREEN_CAST: &str = "org.freedesktop.portal.ScreenCast";
const REMOTE_DESKTOP: &str = "org.freedesktop.portal.RemoteDesktop";
const MONITOR: u32 = 1;
const KEYBOARD_AND_POINTER: u32 = 1 | 2;

/// Whether the desktop can share its screen, its keyboard and its pointer.
pub fn portal_shares() -> bool {
    bus::ask_session(async |bus| {
        let screen = (PORTAL, PORTAL_PATH, SCREEN_CAST);
        let sources: u32 = bus::property(bus, screen, "AvailableSourceTypes").await?;
        let input = (PORTAL, PORTAL_PATH, REMOTE_DESKTOP);
        let devices: u32 = bus::property(bus, input, "AvailableDeviceTypes").await?;
        Some(sources & MONITOR != 0 && devices & KEYBOARD_AND_POINTER == KEYBOARD_AND_POINTER)
    })
    .unwrap_or(false)
}
