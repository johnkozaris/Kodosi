use std::{collections::BTreeMap, sync::Mutex};

use super::*;
use crate::network::{
    backend_client::tests::signed_in_at,
    fake_backend::{Request, admits, serve},
};

/// The owner's sessions as the server keeps them. All of them run on this computer.
#[derive(Default)]
struct Server {
    sessions: BTreeMap<String, Value>,
    refuses: BTreeSet<String>,
    silent: bool,
}

impl Server {
    fn answer(&mut self, request: &Request) -> (u16, Value) {
        let (method, path) = request.line.split_once(' ').unwrap();
        let mut parts = path.trim_start_matches("/api/sessions").split('/').skip(1);
        let Some(id) = parts.next() else {
            return (200, self.sessions.values().cloned().collect());
        };
        if self.refuses.contains(id) {
            return (403, json!({"error": "This operation is not authorized."}));
        }
        if self.silent && method == "PUT" {
            return (503, Value::Null);
        }
        let session = self.sessions.get_mut(id).unwrap();
        if method == "PUT" {
            let body: Value = serde_json::from_slice(&request.body).unwrap();
            assert_eq!(body["expectedRevision"], session["authorizationRevision"]);
            match parts.next().unwrap() {
                "members" => session["sharedWith"] = body["userIds"].clone(),
                "project" => session["projectId"] = body["projectId"].clone(),
                other => panic!("unexpected write: {other}"),
            }
            session["authorizationRevision"] =
                json!(session["authorizationRevision"].as_u64().unwrap() + 1);
        }
        (200, session.clone())
    }
}

async fn host() -> (tempfile::TempDir, BackendClient, Arc<Mutex<Server>>) {
    let server = Arc::new(Mutex::new(Server::default()));
    let answering = Arc::clone(&server);
    let address = serve(move |request| {
        admits(&request.line).unwrap_or_else(|| answering.lock().unwrap().answer(request))
    })
    .await;
    let (root, network, _user) = signed_in_at(&address).await;
    (root, network, server)
}

/// Hosts a session that the server lists with a project and people, and here with its own people.
async fn hosted(
    network: &BackendClient,
    server: &Mutex<Server>,
    listed: (Option<Uuid>, &[&str]),
    chosen: &[&str],
) -> Arc<Publication> {
    let credentials = network.credentials().unwrap();
    let (project, people) = listed;
    let row = json!({
        "id":Uuid::now_v7(),"incarnationId":Uuid::now_v7(),"name":"Terminal","ownerUserId":credentials.user_id,
        "ownerName":"Owner","hostDeviceId":credentials.keys.device_id,"hostName":"Laptop","projectId":project,
        "projectName":null,"sharedWith":people,"authorizationRevision":1,"hostOnline":true,"projectSequence":0,
        "hidden":false,"markedUnread":false,"dosi":false
    });
    let dto: SessionDto = serde_json::from_value(row.clone()).unwrap();
    server
        .lock()
        .unwrap()
        .sessions
        .insert(dto.id.to_string(), row);
    let local = LocalPublication {
        session_id: dto.id,
        incarnation_id: dto.incarnation_id,
        name: dto.name.clone(),
        project_id: None,
        project_sequence: 0,
        shared_with: chosen.iter().map(|&user| user.to_owned()).collect(),
        restored_from: None,
        dosi: false,
    };
    let (requests, _) = mpsc::channel(1);
    let (_, output) = tokio::sync::broadcast::channel(1);
    let status = tokio::sync::watch::Sender::default().subscribe();
    let id = dto.id;
    let publication = Arc::new(Publication::new(local, requests, output, status, dto));
    network
        .inner
        .publications
        .lock()
        .await
        .insert(id, Arc::clone(&publication));
    publication
}

async fn change(publication: &Publication, fields: Value) -> Value {
    let info = &publication.sharing.read().await.local;
    let mut args = json!({
        "requestId":Uuid::now_v7(),"sessionId":info.session_id,
        "expectedRuntimeIncarnationId":info.incarnation_id
    });
    args.as_object_mut()
        .unwrap()
        .extend(fields.as_object().unwrap().clone());
    args
}

#[tokio::test]
async fn a_removal_that_the_server_did_not_hear_shows_at_once_and_can_be_repeated() {
    let (_root, network, server) = host().await;
    let session = hosted(&network, &server, (None, &["ben"]), &["ben"]).await;
    server.lock().unwrap().silent = true;
    let mut events = network.events();
    let remove = change(&session, json!({"userIds":[],"expectedUserIds":["ben"]})).await;
    assert!(network.execute("session.share", remove).await.is_err());
    let NetworkEvent::Sharing(told) = events.try_recv().unwrap().event else {
        panic!("the runtime did not hear whom the session is shared with");
    };
    assert!(told.shared_with.is_empty());

    server.lock().unwrap().silent = false;
    let again = change(&session, json!({"userIds":[],"expectedUserIds":[]})).await;
    network.execute("session.share", again).await.unwrap();
    assert!(!*session.pending_revocations.lock().await);
    let server = server.lock().unwrap();
    assert_eq!(
        server.sessions.values().next().unwrap()["sharedWith"],
        json!([])
    );
}

#[tokio::test]
async fn a_session_that_the_server_refuses_does_not_hold_back_the_removals_of_the_others() {
    let (_root, network, server) = host().await;
    let first = hosted(&network, &server, (None, &["ben"]), &[]).await;
    let second = hosted(&network, &server, (None, &["ben", "cara"]), &["cara"]).await;
    for publication in [&first, &second] {
        *publication.pending_revocations.lock().await = true;
    }
    let refused = network.publications().await[0]
        .sharing
        .read()
        .await
        .local
        .session_id;
    server.lock().unwrap().refuses.insert(refused.to_string());
    assert!(network.reconcile_shares().await.is_err());
    for publication in [first, second] {
        let info = publication.sharing.read().await.local.clone();
        let waits = info.session_id == refused;
        assert_eq!(*publication.pending_revocations.lock().await, waits);
        let listed = server.lock().unwrap().sessions[&info.session_id.to_string()]["sharedWith"]
            .as_array()
            .unwrap()
            .contains(&json!("ben"));
        assert_eq!(listed, waits);
    }
}

#[tokio::test]
async fn a_computer_that_did_not_take_a_project_still_moves_its_session() {
    let (_root, network, server) = host().await;
    let claimed = Uuid::now_v7();
    let session = hosted(&network, &server, (Some(claimed), &["ben"]), &[]).await;
    let leave = |expected: Option<Uuid>| json!({"projectId":null,"expectedProjectId":expected,"expectedUserIds":[]});
    let shown_elsewhere = change(&session, leave(Some(claimed))).await;
    assert!(
        network
            .execute("session.attachProject", shown_elsewhere)
            .await
            .is_err(),
        "this computer shows the session in no project"
    );
    let shown_here = change(&session, leave(None)).await;
    network
        .execute("session.attachProject", shown_here)
        .await
        .unwrap();
    let server = server.lock().unwrap();
    assert_eq!(
        server.sessions.values().next().unwrap()["projectId"],
        Value::Null
    );
}
