use serde_json::{Value, json};

use super::*;
use crate::network::{
    AccountNews, BackendClient, NetworkEvent, backend_client::tests::signed_in_at,
    fake_backend::Script,
};

fn held(expires_at: u64) -> Tokens {
    Tokens {
        access_token: "old".to_owned().into(),
        refresh_token: Some("refresh".to_owned().into()),
        expires_at,
    }
}

/// A person whose pass holds until then, at a server that is the sign-in service too.
async fn signed_in(server: &Script, expires_at: u64) -> (tempfile::TempDir, BackendClient) {
    let (root, network, _user) = signed_in_at(&server.address).await;
    let account = network.credentials().unwrap().account;
    account.state().settled = true;
    account.pass.take(held(expires_at), true);
    (root, network)
}

fn service(server: &Script) -> (u16, Value) {
    let address = &server.address;
    let addresses = json!({
        "issuer": address,
        "authorization_endpoint": format!("{address}/auth"),
        "token_endpoint": format!("{address}/token"),
        "device_authorization_endpoint": format!("{address}/device"),
    });
    (200, addresses)
}

fn renewed() -> (u16, Value) {
    let tokens = json!({
        "access_token": "new", "refresh_token": "next", "expires_in": 600, "token_type": "Bearer"
    });
    (200, tokens)
}

#[tokio::test]
async fn a_refused_request_goes_out_again_with_a_new_pass() {
    let server = Script::start().await;
    let (_root, network) = signed_in(&server, u64::MAX).await;
    let _asked = server.asked();
    server.answers([
        (401, json!({})),
        service(&server),
        renewed(),
        (200, json!({"id": "me"})),
    ]);
    let credentials = network.credentials().unwrap();
    let me: Value = credentials.person().get("api/me").await.unwrap();
    assert_eq!(me["id"], "me");
    let asked = server.asked();
    assert_eq!(
        (asked[0].as_str(), asked[3].as_str()),
        ("GET /api/me", "GET /api/me")
    );
    assert!(asked[2].starts_with("POST /token ") && asked[2].contains("refresh_token=refresh"));
    let saved = network.inner.secrets.load("tokens").unwrap().unwrap();
    assert!(saved.contains("\"new\"") && saved.contains("\"next\""));
}

#[tokio::test]
async fn a_pass_is_renewed_in_time_while_others_work_with_the_sign_in() {
    let server = Script::start().await;
    let (_root, network) = signed_in(&server, 0).await;
    let _asked = server.asked();
    server.answers([service(&server), renewed(), (204, Value::Null)]);
    let _working = network.inner.operations.read().await;
    assert!(matches!(
        network.look_after_sign_in().await,
        Err(Error::Busy)
    ));
    let asked = server.asked();
    assert_eq!(asked[2], "POST /api/me/connections/renew");
    assert_eq!(
        network
            .credentials()
            .unwrap()
            .account
            .pass
            .token()
            .unwrap()
            .as_str(),
        "new"
    );
}

#[tokio::test]
async fn a_sign_in_that_the_service_renews_no_more_ends_by_itself() {
    let server = Script::start().await;
    let (_root, network) = signed_in(&server, 0).await;
    let _asked = server.asked();
    server.answers([service(&server), (400, json!({"error": "invalid_grant"}))]);
    let mut events = network.events();
    tokio::spawn(network.clone().stay_signed_in());
    network.retry_now();
    while !matches!(
        events.recv().await.unwrap().event,
        NetworkEvent::Account(AccountNews::Changed)
    ) {}
    assert_eq!(network.ended().unwrap().over, Over::Ended);
    assert!(network.person().is_none());
    assert!(network.inner.secrets.load("tokens").unwrap().is_none());
}
