#[cfg(feature = "host")]
use super::super::channel::tests::channel_keys;
use super::*;
#[cfg(feature = "host")]
use crate::identity::keys::DeviceKeys;
use crate::network::terminal_connections::peers;
use bytes::Bytes;

#[cfg(feature = "host")]
fn peers_of(keys: &DeviceKeys) -> Arc<Peers> {
    Peers::new(Arc::new(channel_keys(keys)))
}

#[cfg(feature = "host")]
async fn on_this_computer(peers: &Arc<Peers>) -> Vec<(SocketAddr, bool)> {
    let port = peers
        .bind()
        .await
        .unwrap()
        .socket
        .local_addr()
        .unwrap()
        .port();
    vec![(SocketAddr::from((Ipv4Addr::LOCALHOST, port)), true)]
}

#[cfg(feature = "host")]
#[tokio::test]
async fn a_viewer_reaches_the_host_that_expects_it_and_each_route_gets_its_own_lane() {
    let (host_keys, viewer_keys) = (
        DeviceKeys::generate().unwrap(),
        DeviceKeys::generate().unwrap(),
    );
    let (host, viewer) = (peers_of(&host_keys), peers_of(&viewer_keys));
    let address = on_this_computer(&host).await;
    let socket = viewer.bind().await.unwrap();
    for candidates in [address, Vec::new()] {
        let pipe = Uuid::now_v7();
        let cancelled = host.expect(viewer_keys.signing_public(), pipe);
        let expected = host.expect(viewer_keys.signing_public(), pipe);
        drop(cancelled);
        let (arrived, reached) = tokio::join!(
            expected.meet(&[]),
            socket.reach_at(host_keys.signing_public(), candidates, pipe),
        );
        let (mut arrived, mut reached) = (arrived.unwrap(), reached.unwrap());
        reached
            .queue(&[], Bytes::copy_from_slice(pipe.as_bytes()))
            .unwrap();
        assert!(matches!(reached.next().await, LaneEvent::Sent));
        assert_eq!(arrived.reader.recv().await.unwrap(), pipe.as_bytes());
        arrived.queue(&[], Bytes::from_static(b"back")).unwrap();
        assert!(matches!(arrived.next().await, LaneEvent::Sent));
        assert_eq!(reached.reader.recv().await.unwrap(), b"back");
    }
}

#[cfg(feature = "host")]
#[tokio::test]
async fn a_host_takes_no_stream_from_a_device_that_no_route_expects() {
    let (host_keys, viewer_keys, stranger_keys) = (
        DeviceKeys::generate().unwrap(),
        DeviceKeys::generate().unwrap(),
        DeviceKeys::generate().unwrap(),
    );
    let (host, stranger) = (peers_of(&host_keys), peers_of(&stranger_keys));
    let pipe = Uuid::now_v7();
    let _expected = host.expect(viewer_keys.signing_public(), pipe);
    let address = on_this_computer(&host).await;
    assert!(
        stranger
            .bind()
            .await
            .unwrap()
            .reach_at(host_keys.signing_public(), address, pipe)
            .await
            .is_none()
    );
}

#[cfg(feature = "host")]
#[tokio::test]
async fn a_viewer_leaves_a_device_that_proves_another_key() {
    let (host_keys, viewer_keys) = (
        DeviceKeys::generate().unwrap(),
        DeviceKeys::generate().unwrap(),
    );
    let (host, viewer) = (peers_of(&host_keys), peers_of(&viewer_keys));
    let pipe = Uuid::now_v7();
    let _expected = host.expect(viewer_keys.signing_public(), pipe);
    let address = on_this_computer(&host).await;
    let elsewhere = DeviceKeys::generate().unwrap();
    assert!(
        viewer
            .bind()
            .await
            .unwrap()
            .reach_at(elsewhere.signing_public(), address, pipe)
            .await
            .is_none()
    );
}

#[cfg(feature = "host")]
pub(in super::super) fn granted(
    host: &Arc<Peers>,
    viewer: &Arc<Peers>,
    relay: SocketAddr,
    pipe: Uuid,
) -> [RelayPlace; 2] {
    let places = [host, viewer].map(|peers| RelayPlace::new(peers, pipe));
    for (peers, slot) in [(host, 1), (viewer, 0)] {
        peers.relay_at(Some(relay.to_string()));
        let (pipe, grant) = Grant::read(&serde_json::json!({
            "type": "relayed",
            "pipe": pipe,
            "allocation": "AQIDBAUGBw==",
            "slot": slot,
            "secret": "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=",
            "now": 0,
        }))
        .unwrap();
        peers.relayed(pipe, grant);
    }
    places
}

#[cfg(feature = "host")]
pub(crate) async fn relay_for_tests() -> SocketAddr {
    let socket = tokio::net::UdpSocket::bind((Ipv4Addr::LOCALHOST, 0))
        .await
        .unwrap();
    let address = socket.local_addr().unwrap();
    tokio::spawn(async move {
        let mut slots = [None, None];
        let mut packet = [0; 2048];
        loop {
            let (size, from) = socket.recv_from(&mut packet).await.unwrap();
            match packet[0] {
                0x11 => {
                    slots[usize::from(packet[8])] = Some(from);
                    packet[0] = 0x12;
                    socket.send_to(&packet[..9], from).await.unwrap();
                }
                0x10 => {
                    let to = match slots {
                        [Some(first), second] if first == from => second,
                        [first, Some(second)] if second == from => first,
                        _ => None,
                    };
                    if let Some(to) = to {
                        socket.send_to(&packet[..size], to).await.unwrap();
                    }
                }
                _ => {}
            }
        }
    });
    address
}

#[cfg(feature = "host")]
#[tokio::test]
async fn devices_that_find_no_straight_path_meet_through_the_relay() {
    let (host_keys, viewer_keys) = (
        DeviceKeys::generate().unwrap(),
        DeviceKeys::generate().unwrap(),
    );
    let (host, viewer) = (peers_of(&host_keys), peers_of(&viewer_keys));
    let relay = relay_for_tests().await;
    let pipe = Uuid::now_v7();
    let places = granted(&host, &viewer, relay, pipe);
    let expected = host.expect(viewer_keys.signing_public(), pipe);
    let (arrived, reached) = tokio::join!(
        expected.meet(&[]),
        viewer.reach(host_keys.signing_public(), &[], pipe),
    );
    let (mut arrived, mut reached) = (arrived.unwrap(), reached.unwrap());
    reached
        .queue(&[], Bytes::from_static(b"through the relay"))
        .unwrap();
    assert!(matches!(reached.next().await, LaneEvent::Sent));
    assert_eq!(arrived.reader.recv().await.unwrap(), b"through the relay");
    arrived.queue(&[], Bytes::from_static(b"back")).unwrap();
    assert!(matches!(arrived.next().await, LaneEvent::Sent));
    assert_eq!(reached.reader.recv().await.unwrap(), b"back");

    drop((arrived, reached, places));
    drop(granted(&host, &viewer, relay, Uuid::now_v7()));
    assert!(
        viewer.grants.lock().unwrap().get(&pipe).is_none(),
        "a pipe that ended takes no more grants"
    );
}

#[cfg(feature = "host")]
pub(crate) async fn listening(peers: &Arc<Peers>) -> SocketAddr {
    on_this_computer(peers).await[0].0
}

#[test]
fn a_private_address_counts_only_on_a_network_of_this_computer() {
    let networks = [
        Network {
            ip: "192.168.1.25".parse().unwrap(),
            mask: "255.255.255.0".parse().unwrap(),
        },
        Network {
            ip: "2001:db8:1::5".parse().unwrap(),
            mask: "ffff:ffff:ffff:ffff::".parse().unwrap(),
        },
    ];
    let theirs = [
        "203.0.113.9:1",
        "192.168.1.30:1",
        "10.0.0.5:1",
        "169.254.1.1:1",
        "127.0.0.1:1",
        "192.168.1.31:0",
        "[fe80::1]:1",
        "[fd00::1]:1",
        "[2001:db8:2::9]:1",
        "[::ffff:192.168.1.32]:1",
    ]
    .map(|address| address.parse::<SocketAddr>().unwrap());
    let address = |text: &str| text.parse::<SocketAddr>().unwrap();
    assert_eq!(
        usable(&theirs, &networks, true),
        [
            (address("192.168.1.30:1"), true),
            (address("192.168.1.32:1"), true),
            (address("[2001:db8:2::9]:1"), false),
            (address("203.0.113.9:1"), false),
        ]
    );
    assert_eq!(
        usable(&theirs, &networks, false),
        [
            (address("192.168.1.30:1"), true),
            (address("192.168.1.32:1"), true),
            (address("203.0.113.9:1"), false),
        ]
    );
}
