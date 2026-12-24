//! The networks of this device, and the addresses that another device can be tried at.

use std::net::{IpAddr, SocketAddr};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Network {
    pub(super) ip: IpAddr,
    pub(super) mask: IpAddr,
}

pub(super) fn own_networks() -> Vec<Network> {
    if_addrs::get_if_addrs()
        .unwrap_or_default()
        .into_iter()
        .filter(if_addrs::Interface::is_oper_up)
        .filter(|interface| !interface.is_loopback())
        .filter_map(|interface| match interface.addr {
            if_addrs::IfAddr::V4(address) if !address.ip.is_link_local() => Some(Network {
                ip: IpAddr::V4(address.ip),
                mask: IpAddr::V4(address.netmask),
            }),
            if_addrs::IfAddr::V6(address)
                if !address.ip.is_unicast_link_local() && !address.ip.is_unspecified() =>
            {
                Some(Network {
                    ip: IpAddr::V6(address.ip),
                    mask: IpAddr::V6(address.netmask),
                })
            }
            _ => None,
        })
        .collect()
}

fn same_network(network: &Network, ip: IpAddr) -> bool {
    match (network.ip, network.mask, ip) {
        (IpAddr::V4(own), IpAddr::V4(mask), IpAddr::V4(other)) => {
            own.to_bits() & mask.to_bits() == other.to_bits() & mask.to_bits()
        }
        (IpAddr::V6(own), IpAddr::V6(mask), IpAddr::V6(other)) => {
            own.to_bits() & mask.to_bits() == other.to_bits() & mask.to_bits()
        }
        _ => false,
    }
}

pub(super) fn is_lan(ip: IpAddr, networks: &[Network]) -> bool {
    let ip = ip.to_canonical();
    networks.iter().any(|network| same_network(network, ip))
}

pub(super) fn usable(
    theirs: &[SocketAddr],
    networks: &[Network],
    dual: bool,
) -> Vec<(SocketAddr, bool)> {
    let mut usable = theirs
        .iter()
        .map(|address| SocketAddr::new(address.ip().to_canonical(), address.port()))
        .filter(|address| address.port() != 0 && (dual || address.is_ipv4()))
        .filter_map(|address| {
            let lan = is_lan(address.ip(), networks);
            let worth = match address.ip() {
                IpAddr::V4(ip) => {
                    !(ip.is_unspecified()
                        || ip.is_link_local()
                        || ip.is_multicast()
                        || ip.is_broadcast())
                        && (lan || !(ip.is_private() || ip.is_loopback()))
                }
                IpAddr::V6(ip) => {
                    !(ip.is_unspecified() || ip.is_unicast_link_local() || ip.is_multicast())
                        && (lan || !(ip.is_unique_local() || ip.is_loopback()))
                }
            };
            worth.then_some((address, lan))
        })
        .collect::<Vec<_>>();
    usable.sort_by_key(|(address, lan)| (!lan, address.is_ipv4()));
    usable.dedup();
    usable
}
