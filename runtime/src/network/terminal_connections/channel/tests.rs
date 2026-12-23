use tokio::sync::mpsc;

pub(in crate::network::terminal_connections) fn noise(length: usize) -> Vec<u8> {
    let mut state = 0x9E37_79B9_7F4A_7C15_u64;
    Vec::from_fn(length, |_| {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        state.to_be_bytes()[0]
    })
}

pub(in crate::network::terminal_connections) fn stand_in_snapshot(length: usize) -> Vec<u8> {
    let mut snapshot = ghostty_vt::Terminal::new(80, 24, ghostty_vt::TerminalPolicy::default())
        .and_then(|mut terminal| {
            terminal.visible_snapshot(crate::terminal::snapshot_limits(u64::MAX))
        })
        .expect("snapshot");
    snapshot.truncate(length);
    snapshot.extend(noise(length - snapshot.len()));
    snapshot
}

use super::*;
use crate::identity::keys::DeviceKeys;

pub(in crate::network::terminal_connections) struct Pipe {
    pub(in crate::network::terminal_connections) outgoing: mpsc::Sender<Vec<u8>>,
    pub(in crate::network::terminal_connections) incoming: mpsc::Receiver<Vec<u8>>,
    pub(in crate::network::terminal_connections) change: Option<fn(&mut Vec<u8>)>,
}

#[cfg(feature = "host")]
impl Channel<Pipe> {
    pub(in crate::network::terminal_connections) fn writer(&self) -> mpsc::Sender<Vec<u8>> {
        self.transport.outgoing.clone()
    }
}

impl Transport for Pipe {
    fn send<'a>(
        &self,
        bytes: &'a mut Option<Vec<u8>>,
    ) -> impl Future<Output = Result<()>> + Send + use<'a> {
        let outgoing = self.outgoing.clone();
        let change = self.change;
        async move {
            let permit = outgoing.reserve().await.map_err(|_| Error::Closed)?;
            if let Some(mut payload) = bytes.take() {
                if let Some(change) = change {
                    change(&mut payload);
                }
                permit.send(payload);
            }
            Ok(())
        }
    }

    async fn receive(&mut self) -> Result<Option<Bytes>> {
        Ok(self.incoming.recv().await.map(Bytes::from))
    }
}

pub(in crate::network::terminal_connections) fn pipes() -> (Pipe, Pipe) {
    let (left, right_incoming) = mpsc::channel(64);
    let (right, left_incoming) = mpsc::channel(64);
    (
        Pipe {
            outgoing: left,
            incoming: left_incoming,
            change: None,
        },
        Pipe {
            outgoing: right,
            incoming: right_incoming,
            change: None,
        },
    )
}

pub(in crate::network::terminal_connections) fn channel_keys(keys: &DeviceKeys) -> ChannelKeys {
    ChannelKeys::new(keys.signing_pkcs8(), keys.signing_public()).unwrap()
}

#[cfg(feature = "host")]
#[test]
fn quic_initial_protection_does_not_expand_the_traffic_suites() {
    let keys = channel_keys(&DeviceKeys::generate().unwrap());
    for config in [
        keys.client.crypto_provider(),
        keys.server.crypto_provider(),
        keys.direct_client.crypto_provider(),
        keys.direct_server.crypto_provider(),
    ] {
        assert_eq!(
            config.cipher_suites,
            [provider::cipher_suite::TLS13_AES_256_GCM_SHA384]
        );
    }
    // Exercise both constructors before handing the configurations to noq,
    // which assumes neither can fail when it opens a connection.
    rustls::quic::ClientConnection::new(
        keys.direct_client(),
        rustls::quic::Version::V1,
        ServerName::try_from("host.kodosi.invalid").unwrap(),
        Vec::new(),
    )
    .unwrap();
    rustls::quic::ServerConnection::new(
        keys.direct_server(),
        rustls::quic::Version::V1,
        Vec::new(),
    )
    .unwrap();
}

pub(in crate::network::terminal_connections) async fn pair(
    host: &DeviceKeys,
    viewer: &DeviceKeys,
) -> (Channel<Pipe>, Channel<Pipe>) {
    join(
        &channel_keys(host),
        &channel_keys(viewer),
        host.signing_public(),
    )
    .await
}

async fn join(
    host: &ChannelKeys,
    viewer: &ChannelKeys,
    host_key: &[u8],
) -> (Channel<Pipe>, Channel<Pipe>) {
    let (near, far) = pipes();
    let (accepted, connected) = tokio::join!(
        Channel::accept(far, host),
        Channel::connect(near, viewer, "host-device", host_key),
    );
    (connected.unwrap(), accepted.unwrap())
}

#[tokio::test]
async fn a_second_channel_of_two_devices_resumes_and_the_host_sends_before_the_viewer_ends_the_handshake()
 {
    let (host, viewer) = (
        DeviceKeys::generate().unwrap(),
        DeviceKeys::generate().unwrap(),
    );
    let (host_keys, viewer_keys) = (channel_keys(&host), channel_keys(&viewer));
    let (mut near, mut far) = join(&host_keys, &viewer_keys, host.signing_public()).await;
    assert!(!near.resumed() && !far.resumed());
    far.send(&Frame::Refresh).await.unwrap();
    assert!(matches!(
        near.receive().await,
        Ok(Some((Frame::Refresh, _)))
    ));
    drop((near, far));

    let (near, far) = pipes();
    let accepting = Channel::accept(far, &host_keys);
    let connecting = Channel::connect(near, &viewer_keys, "host-device", host.signing_public());
    tokio::pin!(accepting, connecting);
    let mut hosted = tokio::select! {
        accepted = &mut accepting => accepted.unwrap(),
        _ = &mut connecting => panic!("the viewer ended the handshake first"),
    };
    assert!(hosted.resumed());
    assert_eq!(hosted.peer_key().unwrap(), viewer.signing_public());
    hosted.send(&Frame::Ack { received: 9 }).await.unwrap();
    let mut view = connecting.await.unwrap();
    assert!(view.resumed());
    assert_eq!(view.peer_key().unwrap(), host.signing_public());
    assert!(matches!(
        view.receive().await,
        Ok(Some((Frame::Ack { received: 9 }, _)))
    ));
    view.send(&Frame::Refresh).await.unwrap();
    assert!(matches!(
        hosted.receive().await,
        Ok(Some((Frame::Refresh, _)))
    ));

    let other = channel_keys(&DeviceKeys::generate().unwrap());
    let (near, far) = pipes();
    let (accepted, connected) = tokio::join!(
        Channel::accept(far, &other),
        Channel::connect(near, &viewer_keys, "host-device", host.signing_public()),
    );
    assert!(matches!(connected, Err(Error::Trust(_))));
    drop(accepted);
}

#[tokio::test]
async fn two_devices_prove_their_keys_and_exchange_whole_frames_in_order_until_one_is_changed() {
    let (host, viewer) = (
        DeviceKeys::generate().unwrap(),
        DeviceKeys::generate().unwrap(),
    );
    let (mut near, mut far) = pair(&host, &viewer).await;
    assert_eq!(far.peer_key().unwrap(), viewer.signing_public());
    assert_eq!(near.peer_key().unwrap(), host.signing_public());
    near.send(&Frame::InputAck { offset: 1 }).await.unwrap();
    near.send(&Frame::Refresh).await.unwrap();
    assert!(matches!(
        far.receive().await.unwrap(),
        Some((Frame::InputAck { offset: 1 }, _))
    ));
    assert!(matches!(
        far.receive().await.unwrap(),
        Some((Frame::Refresh, _))
    ));

    // The other device refuses a longer message.
    far.transport.change = Some(|message| assert!(message.len() <= MESSAGE_BYTES));
    let sent = serde_json::json!({"data": "a".repeat(400_000)});
    let (request_id, value) = (uuid::Uuid::nil(), sent.clone());
    let large = Frame::ControlValue { request_id, value };
    far.send(&large).await.unwrap();
    let Some((Frame::ControlValue { value, .. }, _)) = near.receive().await.unwrap() else {
        panic!("the value");
    };
    assert_eq!(value, sent);

    near.transport.change = Some(|bytes| {
        let last = bytes.len() - 1;
        bytes[last] ^= 1;
    });
    near.send(&Frame::Refresh).await.unwrap();
    assert!(far.receive().await.is_err());
}

fn channel_keys_of_version(keys: &DeviceKeys, version: u32) -> ChannelKeys {
    let keys = channel_keys(keys);
    let protocol = format!("kodosi-channel/{version}").into_bytes();
    let mut client = (*keys.client).clone();
    client.alpn_protocols = vec![protocol.clone()];
    let mut server = (*keys.server).clone();
    server.alpn_protocols = vec![protocol];
    ChannelKeys {
        client: Arc::new(client),
        server: Arc::new(server),
        ..keys
    }
}

#[tokio::test]
async fn an_older_peer_meets_this_one_at_its_own_version_and_this_one_says_so() {
    let (host, viewer) = (
        DeviceKeys::generate().unwrap(),
        DeviceKeys::generate().unwrap(),
    );
    let older = crate::protocol::CHANNEL_VERSION - 1;
    let protocol = format!("kodosi-channel/{older}").into_bytes();
    let (view, hosted) = join(
        &channel_keys(&host),
        &channel_keys_of_version(&viewer, older),
        host.signing_public(),
    )
    .await;
    assert_eq!(hosted.tls.alpn_protocol(), Some(protocol.as_slice()));
    assert!(matches!(
        hosted.version(),
        Err(Error::ChannelVersion { peer_newer: false })
    ));
    drop(view);
    let (view, hosted) = join(
        &channel_keys_of_version(&host, older),
        &channel_keys(&viewer),
        host.signing_public(),
    )
    .await;
    assert_eq!(view.tls.alpn_protocol(), Some(protocol.as_slice()));
    assert!(matches!(
        view.version(),
        Err(Error::ChannelVersion { peer_newer: false })
    ));
    drop(hosted);
}

#[tokio::test]
async fn a_viewer_refuses_a_host_that_has_another_key() {
    let keys = || channel_keys(&DeviceKeys::generate().unwrap());
    let approved = DeviceKeys::generate().unwrap();
    let (near, far) = pipes();
    let (host, viewer) = (keys(), keys());
    let (_accepted, connected) = tokio::join!(
        Channel::accept(far, &host),
        Channel::connect(near, &viewer, "host-device", approved.signing_public()),
    );
    assert!(matches!(connected, Err(Error::Trust(_))));
}
