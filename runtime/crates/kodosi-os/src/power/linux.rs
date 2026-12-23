use std::{collections::HashMap, io, os::fd::OwnedFd};

use zbus::{Connection, OwnedObjectPath, Proxy, Variant};

use crate::bus;

const PORTAL: &str = "org.freedesktop.portal.Desktop";
const PORTAL_PATH: &str = "/org/freedesktop/portal/desktop";
const PORTAL_SUSPEND: u32 = 4;
const POWER_SUPPLIES: &str = "/sys/class/power_supply";

// Since systemd 257 a logind `sleep` lock also blocks the user's own suspend, so none is taken.
pub struct Awake {
    _idle: Option<OwnedFd>,
    _desktop: Option<DesktopHold>,
}

struct DesktopHold {
    bus: Connection,
    request: OwnedObjectPath,
}

impl Drop for DesktopHold {
    fn drop(&mut self) {
        let request = self.request.clone();
        bus::ask_on(self.bus.clone(), async move |bus| {
            let request = Proxy::new(bus, PORTAL, &request, "org.freedesktop.portal.Request");
            let request = request.await.ok()?;
            request.call::<_, _, ()>("Close", &()).await.ok()
        });
    }
}

impl Awake {
    pub fn hold(reason: &str) -> io::Result<Self> {
        let idle = idle_lock(reason);
        let desktop = desktop_hold(reason);
        if idle.is_none() && desktop.is_none() {
            return Err(io::Error::other(
                "neither logind nor the desktop took the request to stay awake",
            ));
        }
        Ok(Self {
            _idle: idle,
            _desktop: desktop,
        })
    }
}

async fn logind(bus: &Connection) -> Option<Proxy<'static>> {
    let (service, path) = ("org.freedesktop.login1", "/org/freedesktop/login1");
    let manager = Proxy::new(bus, service, path, "org.freedesktop.login1.Manager");
    manager.await.ok()
}

fn idle_lock(reason: &str) -> Option<OwnedFd> {
    let reason = reason.to_owned();
    bus::ask_system(async move |bus| {
        let lock = ("idle", "Kodosi", reason.as_str(), "block");
        let lock: zbus::OwnedFd = logind(bus).await?.call("Inhibit", &lock).await.ok()?;
        Some(OwnedFd::from(lock))
    })
}

fn desktop_hold(reason: &str) -> Option<DesktopHold> {
    let reason = reason.to_owned();
    bus::ask_session(async move |bus| {
        let portal = Proxy::new(bus, PORTAL, PORTAL_PATH, "org.freedesktop.portal.Inhibit");
        let portal = portal.await.ok()?;
        let options = HashMap::from([("reason", Variant::from(reason.as_str()))]);
        let hold = ("", PORTAL_SUSPEND, options);
        Some(DesktopHold {
            request: portal.call("Inhibit", &hold).await.ok()?,
            bus: bus.clone(),
        })
    })
}

pub const fn sleeps_with_its_screen() -> bool {
    false
}

pub fn on_battery() -> bool {
    let Ok(supplies) = std::fs::read_dir(POWER_SUPPLIES) else {
        return false;
    };
    let mut discharging = false;
    for supply in supplies.flatten() {
        let read =
            |name: &str| std::fs::read_to_string(supply.path().join(name)).unwrap_or_default();
        match read("type").trim() {
            "Mains" | "USB" if read("online").trim() == "1" => return false,
            "Battery"
                if read("scope").trim() != "Device" && read("status").trim() == "Discharging" =>
            {
                discharging = true;
            }
            _ => {}
        }
    }
    discharging
}

pub fn can_sleep() -> io::Result<()> {
    let answer: Option<String> =
        bus::ask_system(async |bus| logind(bus).await?.call("CanSuspend", &()).await.ok());
    match answer.as_deref() {
        Some("yes") => Ok(()),
        Some(answer) => Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!("logind answers `{answer}` to a suspend that no person confirms"),
        )),
        None => Err(io::Error::other("logind did not answer")),
    }
}

pub fn sleep() -> io::Result<super::Sleep> {
    let answer = bus::ask_system(async |bus| {
        let asked: zbus::Result<()> = logind(bus).await?.call("Suspend", &(false,)).await;
        Some(asked.map_err(|error| error.to_string()))
    });
    let answer = answer.ok_or_else(|| io::Error::other("logind did not answer"))?;
    answer
        .map(|()| super::Sleep::Starts)
        .map_err(io::Error::other)
}
