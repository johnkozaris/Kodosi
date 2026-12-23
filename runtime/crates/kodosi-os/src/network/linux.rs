use std::{collections::HashMap, fs, net::Ipv4Addr, path::Path};

use zbus::{Connection, OwnedObjectPath, OwnedVariant, Proxy};

use super::{Hardware, Link, Medium, Wakes, hardware, unix};
use crate::bus;

const CARDS: &str = "/sys/class/net";
const ETHERNET: &str = "1";
const GATEWAY: u32 = 0x2;
const MANAGER: &str = "org.freedesktop.NetworkManager";
const MANAGER_PATH: &str = "/org/freedesktop/NetworkManager";
const WAKE_BROADCAST: u32 = 0x10;
const WAKE_MAGIC: u32 = 0x40;
const WAKE_DEFAULT: u32 = 0x1;
const WAKE_IGNORE: u32 = 0x8000;

pub(super) fn links() -> Vec<Link> {
    let router = router();
    let cards = unix::cards();
    let managed = network_manager(cards.keys().cloned().collect());
    cards
        .into_iter()
        .filter_map(|(name, card)| {
            let folder = Path::new(CARDS).join(&name);
            let read = |file: &str| fs::read_to_string(folder.join(file)).ok();
            if !folder.join("device").exists() || read("type")?.trim() != ETHERNET {
                return None;
            }
            let (address, prefix) = card.address?;
            let radio = folder.join("wireless").exists() || folder.join("phy80211").exists();
            Some(Link {
                index: card.index,
                medium: if radio { Medium::Radio } else { Medium::Cable },
                hardware: Some(card.hardware?),
                address,
                prefix,
                router: router
                    .as_ref()
                    .filter(|(card, _)| *card == name)
                    .and_then(|(_, hardware)| *hardware),
                wakes: match read("device/power/wakeup").as_deref().map(str::trim) {
                    Some("disabled") => Wakes::Off,
                    device => {
                        let driver = if device == Some("enabled") {
                            Wakes::On
                        } else {
                            Wakes::Unknown
                        };
                        managed
                            .get(&name)
                            .copied()
                            .and_then(decided)
                            .unwrap_or(driver)
                    }
                },
            })
        })
        .collect()
}

pub(super) const fn fast_startup() -> bool {
    false
}

fn network_manager(cards: Vec<String>) -> HashMap<String, u32> {
    bus::ask_system(async move |bus| {
        let mut managed = HashMap::new();
        for card in cards {
            if let Some(flags) = wake_flags(bus, &card).await {
                managed.insert(card, flags);
            }
        }
        Some(managed)
    })
    .unwrap_or_default()
}

async fn wake_flags(bus: &Connection, card: &str) -> Option<u32> {
    const DEVICE: &str = "org.freedesktop.NetworkManager.Device";
    const ACTIVE: &str = "org.freedesktop.NetworkManager.Connection.Active";
    const SETTINGS: &str = "org.freedesktop.NetworkManager.Settings.Connection";
    let manager = Proxy::new(bus, MANAGER, MANAGER_PATH, MANAGER).await.ok()?;
    let device: OwnedObjectPath = manager.call("GetDeviceByIpIface", &card).await.ok()?;
    let device = (MANAGER, device.as_str(), DEVICE);
    let active: OwnedObjectPath = bus::property(bus, device, "ActiveConnection").await?;
    let active = (MANAGER, active.as_str(), ACTIVE);
    let settings: OwnedObjectPath = bus::property(bus, active, "Connection").await?;
    let settings = Proxy::new(bus, MANAGER, &settings, SETTINGS).await.ok()?;
    let mut all: HashMap<String, HashMap<String, OwnedVariant>> =
        settings.call("GetSettings", &()).await.ok()?;
    let wired = all.remove("802-3-ethernet").unwrap_or_default();
    let flags = wired.get("wake-on-lan");
    let flags = flags.and_then(|flags| u32::try_from(flags).ok());
    Some(flags.unwrap_or(WAKE_DEFAULT))
}

const fn decided(flags: u32) -> Option<Wakes> {
    if flags == WAKE_DEFAULT || flags & WAKE_IGNORE != 0 {
        None
    } else if flags & (WAKE_MAGIC | WAKE_BROADCAST) != 0 {
        Some(Wakes::On)
    } else {
        Some(Wakes::Off)
    }
}

fn router() -> Option<(String, Option<Hardware>)> {
    let (card, gateway) = default_route(&fs::read_to_string("/proc/net/route").ok()?)?;
    let known = fs::read_to_string("/proc/net/arp")
        .ok()
        .and_then(|neighbors| neighbor(&neighbors, &card, gateway));
    Some((card, known))
}

fn default_route(routes: &str) -> Option<(String, Ipv4Addr)> {
    routes
        .lines()
        .skip(1)
        .filter_map(|line| {
            let fields = line.split_whitespace().collect::<Vec<_>>();
            let number = |index: usize| u32::from_str_radix(fields.get(index)?, 16).ok();
            let default = number(1)? == 0 && number(7)? == 0 && number(3)? & GATEWAY != 0;
            let metric = fields.get(6)?.parse::<u32>().ok()?;
            default.then_some((
                metric,
                (*fields.first()?).to_owned(),
                Ipv4Addr::from(number(2)?.to_ne_bytes()),
            ))
        })
        .min_by_key(|(metric, ..)| *metric)
        .map(|(_, card, gateway)| (card, gateway))
}

fn neighbor(neighbors: &str, card: &str, address: Ipv4Addr) -> Option<Hardware> {
    neighbors.lines().skip(1).find_map(|line| {
        let fields = line.split_whitespace().collect::<Vec<_>>();
        (fields.first()?.parse() == Ok(address) && fields.get(5) == Some(&card))
            .then(|| hardware(fields.get(3)?, ':'))
            .flatten()
    })
}
