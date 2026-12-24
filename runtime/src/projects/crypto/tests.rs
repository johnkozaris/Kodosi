use super::crypto::*;
use crate::{
    identity::{
        keys::DeviceKeys,
        pins::{IdentityBundle, tests::started},
    },
    network::Result,
};
use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64};
use uuid::Uuid;

pub(crate) fn person() -> (DeviceKeys, IdentityBundle) {
    person_with(Uuid::now_v7().to_string(), None)
}

pub(crate) fn person_with(
    user: String,
    list_expires_at_ms: Option<u64>,
) -> (DeviceKeys, IdentityBundle) {
    let keys = DeviceKeys::generate().unwrap();
    let identity = started(&user, &keys, 1000, list_expires_at_ms);
    (keys, identity)
}

/// The first keys of a project that `owner` makes for these people, wrapped for the owner's device.
pub(crate) fn first_state(
    keys: &DeviceKeys,
    owner: &IdentityBundle,
    others: &[&IdentityBundle],
) -> (State, Secret) {
    let key = secret().unwrap();
    let people = others.iter().copied().chain([owner]);
    let mut state = State {
        project_id: Uuid::now_v7(),
        owner_user_id: owner.user_id.clone(),
        author_id: owner.user_id.clone(),
        device_id: keys.device_id.clone(),
        version: 1,
        epoch: 1,
        created_at_ms: 2000,
        previous_hash: String::new(),
        members: people
            .map(|one| (one.user_id.clone(), one.clone()))
            .collect(),
        recipients: vec![],
        previous_key: None,
        no_recovery: false,
    };
    state.recipients = vec![wrapped(&state, &owner.user_id, keys, &key)];
    (state, key)
}

pub(crate) fn wrapped(state: &State, user: &str, keys: &DeviceKeys, key: &Secret) -> Recipient {
    wrap(state, user, &keys.device_id, keys.project_public(), key).unwrap()
}

/// What the next change of these keys starts from.
pub(crate) fn after(previous: &VerifiedState) -> State {
    let mut state = previous.state.clone();
    state.version += 1;
    state.previous_hash.clone_from(&previous.hash);
    state
}

pub(crate) fn signed(state: &State, keys: &DeviceKeys) -> SignedState {
    let (body, signature) = sign(STATE_DOMAIN, keys, state).unwrap();
    SignedState {
        version: state.version,
        body,
        signature,
    }
}

/// Whether a device that trusts the owner takes this state after the one before it.
pub(crate) fn judged(
    state: &State,
    keys: &DeviceKeys,
    previous: Option<&VerifiedState>,
) -> Result<VerifiedState> {
    let owner = &state.owner_user_id;
    let anchor = state.members[owner].root().unwrap();
    verify_state(
        &signed(state, keys),
        state.project_id,
        owner,
        &anchor,
        previous,
    )
}

proptest::proptest! {
    #[test]
    fn project_ciphertext_is_bound_to_the_entire_record_and_its_byte_budget(
        payload in proptest::collection::vec(proptest::num::u8::ANY, 1..1024),
        version in 1..u64::MAX,
    ) {
        let key = secret().unwrap();
        let mut item = Content {
            project_id: Uuid::now_v7(), id: Uuid::now_v7(), kind: "message".into(),
            version, key_version: 1, epoch: 1, author_id: "ana".into(), device_id: "phone".into(),
            nonce: String::new(), ciphertext: String::new(),
        };
        item.encrypt(&key, &payload).unwrap();
        let bytes = BASE64.decode(&item.ciphertext).unwrap().len();
        assert_eq!(item.decrypt(&key, bytes).unwrap().as_slice(), payload);
        assert!(item.decrypt(&key, bytes - 1).is_err());
        for changed in [
            Content { project_id: item.id, ..item.clone() },
            Content { id: item.project_id, ..item.clone() },
            Content { kind: "task".into(), ..item.clone() },
            Content { version: version + 1, ..item.clone() },
            Content { key_version: 2, ..item.clone() },
            Content { epoch: 2, ..item.clone() },
            Content { author_id: "ben".into(), ..item.clone() },
            Content { device_id: "laptop".into(), ..item.clone() },
            Content { author_id: "an".into(), device_id: "aphone".into(), ..item.clone() },
        ] {
            assert!(changed.decrypt(&key, bytes).is_err());
        }
    }
}

#[test]
fn late_members_read_the_full_history_and_departed_members_cannot_open_future_content() {
    let (alice, owner) = person();
    let (bob, member) = person();
    let (first, first_key) = first_state(&alice, &owner, &[]);
    let project = first.project_id;
    let first = judged(&first, &alice, None).unwrap();
    let mut message = Content {
        project_id: project,
        id: Uuid::now_v7(),
        kind: "message".into(),
        version: 1,
        key_version: 1,
        epoch: 1,
        author_id: owner.user_id.clone(),
        device_id: alice.device_id.clone(),
        nonce: String::new(),
        ciphertext: String::new(),
    };
    let opens = |message: &Content, key: &Secret| {
        message
            .decrypt(key, crate::protocol::PROJECT_ITEM_BYTES)
            .map(|text| text.to_vec())
    };
    let before = b"A message posted before Bob joined";
    message.encrypt(&first_key, before).unwrap();
    let mut joined = after(&first);
    joined
        .members
        .insert(member.user_id.clone(), member.clone());
    joined.recipients = vec![
        wrapped(&joined, &owner.user_id, &alice, &first_key),
        wrapped(&joined, &member.user_id, &bob, &first_key),
    ];
    let joined = judged(&joined, &alice, Some(&first)).unwrap();
    let bob_key = unwrap(&joined.state, &member.user_id, &bob).unwrap();
    assert_eq!(opens(&message, &bob_key).unwrap(), before);

    let second_key = secret().unwrap();
    let mut departed = after(&joined);
    departed.epoch = 2;
    departed.members.remove(&member.user_id);
    departed.previous_key = Some(seal_previous(project, 2, &second_key, &first_key).unwrap());
    departed.recipients = vec![wrapped(&departed, &owner.user_id, &alice, &second_key)];
    judged(&departed, &alice, Some(&joined)).unwrap();
    assert!(unwrap(&departed, &member.user_id, &bob).is_err());
    assert_eq!(
        open_previous(&departed, &second_key).unwrap().as_ref(),
        first_key.as_ref()
    );
    message.epoch = 2;
    message.key_version = 3;
    message.encrypt(&second_key, b"New content").unwrap();
    assert!(opens(&message, &bob_key).is_err());
    assert_eq!(opens(&message, &second_key).unwrap(), b"New content");
    departed.project_id = Uuid::now_v7();
    assert!(open_previous(&departed, &second_key).is_err());
}

#[test]
fn member_cannot_insert_another_identity_or_rewrite_the_project_history() {
    let (alice, owner) = person();
    let (bob, member) = person();
    let (_, charlie) = person();
    let (state, _) = first_state(&alice, &owner, &[&member]);
    let first = judged(&state, &alice, None).unwrap();
    let mut inserted = after(&first);
    inserted.author_id = member.user_id;
    inserted.device_id = bob.device_id.clone();
    inserted.members.insert(charlie.user_id.clone(), charlie);
    assert!(judged(&inserted, &bob, Some(&first)).is_err());
    let mut tampered = signed(&state, &alice);
    tampered.body = BASE64.encode(b"{}");
    let anchor = owner.root().unwrap();
    assert!(verify_state(&tampered, state.project_id, &owner.user_id, &anchor, None).is_err());
}

#[test]
fn a_key_state_that_breaks_one_rule_of_the_project_history_is_refused() {
    let (alice, owner) = person();
    let (bob_keys, bob) = person();
    let (first, _) = first_state(&alice, &owner, &[&bob]);
    let verified = judged(&first, &alice, None).unwrap();
    let (project, anchor) = (first.project_id, owner.root().unwrap());
    let takes = |signed: &SignedState, project, previous| {
        verify_state(signed, project, &owner.user_id, &anchor, previous).is_ok()
    };
    let next = |change: &dyn Fn(&mut State)| {
        let mut state = after(&verified);
        change(&mut state);
        signed(&state, &alice)
    };
    assert!(takes(&next(&|_| {}), project, Some(&verified)));
    assert!(
        !takes(&next(&|_| {}), Uuid::now_v7(), Some(&verified)),
        "a key state of another project is refused"
    );
    let mut renumbered = next(&|_| {});
    renumbered.version = 3;
    assert!(
        !takes(&renumbered, project, Some(&verified)),
        "a key state under another version than its author signed is refused"
    );
    let an_hour_ahead = crate::identity::now_ms() + 60 * 60_000;
    let breaks: [(&str, &dyn Fn(&mut State)); 7] = [
        ("names another owner", &|state| {
            state.owner_user_id.clone_from(&bob.user_id);
        }),
        ("skips a version", &|state| state.version = 3),
        ("is dated ahead of the clock", &|state| {
            state.created_at_ms = an_hour_ahead;
        }),
        ("gives the key to no device", &|state| {
            state.recipients.clear();
        }),
        ("follows another history", &|state| {
            state.previous_hash = "other".to_owned();
        }),
        ("goes back an epoch", &|state| state.epoch = 0),
        ("skips an epoch", &|state| state.epoch = 3),
    ];
    for (rule, change) in breaks {
        assert!(
            !takes(&next(change), project, Some(&verified)),
            "a key state that {rule} is refused"
        );
    }

    let starts = |author: &DeviceKeys, change: &dyn Fn(&mut State)| {
        let mut state = first.clone();
        change(&mut state);
        takes(&signed(&state, author), project, None)
    };
    assert!(starts(&alice, &|_| {}));
    assert!(
        !starts(&bob_keys, &|state| {
            state.author_id.clone_from(&bob.user_id);
            state.device_id.clone_from(&bob_keys.device_id);
        }),
        "only the owner starts the keys of a project"
    );
    let key = secret().unwrap();
    let starts_wrong: [(&str, &dyn Fn(&mut State)); 3] = [
        ("at a later epoch", &|state| state.epoch = 2),
        ("on a history", &|state| {
            state.previous_hash = "other".to_owned();
        }),
        ("with an earlier key", &|state| {
            state.previous_key = Some(seal_previous(project, 1, &key, &key).unwrap());
        }),
    ];
    for (rule, change) in starts_wrong {
        assert!(
            !starts(&alice, change),
            "the first key state does not start {rule}"
        );
    }
}

#[test]
fn a_device_list_past_its_time_keeps_a_member_who_is_absent_or_leaves_but_lets_nobody_join() {
    let (alice, owner) = person();
    let (bob_keys, bob) = person_with(Uuid::now_v7().to_string(), Some(3000));
    let (first, first_key) = first_state(&alice, &owner, &[&bob]);
    let first = judged(&first, &alice, None).unwrap();
    let mut later = after(&first);
    later.created_at_ms = 5000;
    let second = judged(&later, &alice, Some(&first)).unwrap();
    assert!(second.identities.contains_key(&bob.user_id));

    let (_, carol) = person_with(Uuid::now_v7().to_string(), Some(4000));
    let mut joined = after(&second);
    joined.members.insert(carol.user_id.clone(), carol);
    assert!(
        judged(&joined, &alice, Some(&second)).is_err(),
        "a new member needs a current device list"
    );

    later.author_id.clone_from(&bob.user_id);
    later.device_id.clone_from(&bob_keys.device_id);
    assert!(
        judged(&later, &bob_keys, Some(&first)).is_err(),
        "a member who stays and signs needs a current device list"
    );
    later.epoch = 2;
    later.members.remove(&bob.user_id);
    later.previous_key =
        Some(seal_previous(later.project_id, 2, &secret().unwrap(), &first_key).unwrap());
    judged(&later, &bob_keys, Some(&first)).unwrap();
}

#[test]
fn only_the_owner_gives_a_member_a_new_identity_and_only_with_new_project_keys() {
    let (alice, owner) = person();
    let (bob_keys, bob) = person();
    let (first, first_key) = first_state(&alice, &owner, &[&bob]);
    let first = judged(&first, &alice, None).unwrap();
    let (_, bob_again) = person_with(bob.user_id.clone(), None);
    let root = bob_again.root().unwrap();
    assert_ne!(root, bob.root().unwrap());
    let mut replaced = after(&first);
    replaced.members.insert(bob.user_id.clone(), bob_again);
    assert!(
        judged(&replaced, &alice, Some(&first)).is_err(),
        "the project keys did not change"
    );
    replaced.epoch = 2;
    assert!(
        judged(&replaced, &alice, Some(&first)).is_err(),
        "a shared project cannot start fresh"
    );
    let current = secret().unwrap();
    replaced.previous_key =
        Some(seal_previous(replaced.project_id, 2, &current, &first_key).unwrap());
    replaced.recipients = vec![wrapped(&replaced, &owner.user_id, &alice, &current)];
    let mut by_member = replaced.clone();
    by_member.author_id.clone_from(&bob.user_id);
    by_member.device_id.clone_from(&bob_keys.device_id);
    assert!(judged(&by_member, &bob_keys, Some(&first)).is_err());
    let accepted = judged(&replaced, &alice, Some(&first)).unwrap();
    assert_eq!(accepted.identities[&bob.user_id].root, root);
}

#[test]
fn a_project_key_wrap_opens_only_with_both_parts_and_for_its_project_and_device() {
    let (phone, identity) = person();
    let (laptop, _) = person();
    let user = &identity.user_id;
    let (mut state, key) = first_state(&phone, &identity, &[]);
    state.recipients.push(wrapped(&state, user, &laptop, &key));
    for device in [&phone, &laptop] {
        assert_eq!(
            unwrap(&state, user, device).unwrap().as_ref(),
            key.as_ref(),
            "each device of a person opens the wrap that names it"
        );
    }
    let mut elsewhere = state.clone();
    elsewhere.project_id = Uuid::now_v7();
    assert!(unwrap(&elsewhere, user, &phone).is_err());
    let bytes = BASE64.decode(&state.recipients[0].kem_ciphertext).unwrap();
    assert_eq!(bytes.len(), 1088 + 32);
    for part in [0, 1088] {
        let mut changed = bytes.clone();
        changed[part] ^= 1;
        let mut other = state.clone();
        other.recipients[0].kem_ciphertext = BASE64.encode(changed);
        assert!(unwrap(&other, user, &phone).is_err());
    }
    let (other, _) = person();
    state.recipients[0].device_id.clone_from(&other.device_id);
    assert!(unwrap(&state, user, &other).is_err());
}

#[test]
fn a_key_state_and_a_content_read_under_the_name_that_their_authors_signed() {
    let id = Uuid::now_v7();
    let state: State = serde_json::from_value(serde_json::json!({
        "roomId": id, "ownerUserId": "owner", "authorId": "owner", "deviceId": "device", "version": 1,
        "epoch": 1, "createdAtMs": 1, "previousHash": "", "members": {}, "recipients": [], "previousKey": null,
    }))
    .unwrap();
    assert_eq!(state.project_id, id);
    let content: Content = serde_json::from_value(serde_json::json!({
        "roomId": id, "id": id, "kind": "message", "version": 1, "keyVersion": 1, "epoch": 1,
        "authorId": "owner", "deviceId": "device", "nonce": "", "ciphertext": "",
    }))
    .unwrap();
    assert_eq!(content.project_id, id);
}

#[test]
fn no_recovery_states_stay_private_and_never_drop_their_flag() {
    let (alice, owner) = person();
    let (_, bob) = person();
    let (mut state, _) = first_state(&alice, &owner, &[]);
    state.no_recovery = true;
    let first = judged(&state, &alice, None).unwrap();
    assert!(first.state.no_recovery);

    let mut stripped = after(&first);
    stripped.no_recovery = false;
    assert!(judged(&stripped, &alice, Some(&first)).is_err());
    let mut shared = after(&first);
    shared.members.insert(bob.user_id.clone(), bob);
    assert!(judged(&shared, &alice, Some(&first)).is_err());
}
