use serde_json::json;

use super::*;
use crate::{
    identity::friends::{FriendList, Head},
    network::{backend_client::tests::signed_in_at, fake_backend::Script, wire::Change},
};

#[tokio::test]
async fn a_friend_list_that_fails_its_check_waits_and_the_other_changes_still_arrive() {
    let server = Script::start().await;
    let (_root, network, user) = signed_in_at(&server.address).await;
    let credentials = network.credentials().unwrap();
    let (device, key) = (&credentials.keys.device_id, credentials.keys.signing_key());
    let mut list = FriendList::new(&user);
    let (_, first) = list.sign(&Head::default(), device, key).unwrap();
    let (kept, _) = list.sign(&first, device, key).unwrap();
    network
        .inner
        .state
        .lock()
        .await
        .friend_lists
        .put(&user, kept)
        .unwrap();
    server.answers([
        (200, json!([])),
        (200, json!([])),
        (200, json!({"incoming": [], "outgoing": []})),
        (200, json!([])),
        (200, json!({"revision": 1, "lists": []})),
    ]);
    let mut events = network.events();
    let mut waiting = Waiting::default();
    for surface in ["friends", "sessions"] {
        waiting.add(&Change::of(surface)).unwrap();
    }
    network
        .refresh_waiting(&credentials, &mut waiting)
        .await
        .unwrap();
    assert!(waiting.is_empty());
    let requests = server.asked();
    assert_eq!(requests[0], "GET /api/sessions");
    let last = requests.last().unwrap();
    assert!(last.starts_with("GET /api/me/friend-list"));
    let told = std::iter::from_fn(|| events.try_recv().ok())
        .map(|sent| sent.event)
        .collect::<Vec<_>>();
    assert!(matches!(&told[..], [NetworkEvent::Sessions(_)]));
}
