use serde::Deserialize;

use super::{
    BTreeSet, BackendClient, Command, Credentials, Done, Error, IdentityBundle, Method,
    NetworkEvent, Result, Value, VerifiedIdentity, invalid, json, path_segment, unsupported,
    untrusted, wire,
};
use crate::hex::hex;
use crate::identity::{
    friends::{
        Chain, Friend, FriendList, Head, Newest, SignedFriendList, broken, invite, parse_invite,
    },
    pins::Root,
    qr_code,
    recovery::is_recovery_device,
};
use crate::protocol::Befriended;

#[cfg(feature = "host")]
const MISS_WAIT: std::time::Duration = std::time::Duration::from_secs(30);
#[cfg(feature = "host")]
const MOST_MISSES: usize = 64;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct StoredLists {
    revision: u64,
    lists: Vec<SignedFriendList>,
}

impl BackendClient {
    async fn kept_friends(&self, credentials: &Credentials) -> Result<Option<FriendList>> {
        let kept = self.inner.kept.lock().await;
        kept.friend_lists.get(&credentials.user_id)
    }

    async fn keep_friends(&self, credentials: &Credentials, list: SignedFriendList) -> Result<()> {
        let mut kept = self.inner.kept.lock().await;
        kept.friend_lists.put(&credentials.user_id, list)
    }

    async fn stored_friends(
        &self,
        credentials: &Credentials,
        after: Option<u64>,
    ) -> Result<Option<StoredLists>> {
        let path = after.map_or_else(
            || "api/me/friend-list".to_owned(),
            |after| format!("api/me/friend-list?after={after}"),
        );
        match credentials.device().get(&path).await {
            Ok(stored) => Ok(Some(stored)),
            Err(Error::Backend { status: 404, .. }) => Ok(None),
            Err(error) => Err(error),
        }
    }

    pub(super) async fn sync_friends(
        &self,
        credentials: &Credentials,
    ) -> Result<(FriendList, Head)> {
        let _friends = self.inner.friends_sync.lock().await;
        self.sync_friends_locked(credentials).await
    }

    async fn sync_friends_locked(&self, credentials: &Credentials) -> Result<(FriendList, Head)> {
        for _ in 0..3 {
            match self.follow_friends(credentials).await {
                Err(Error::Backend { status: 409, .. }) => {}
                result => return result,
            }
        }
        Err(Error::Busy)
    }

    async fn follow_friends(&self, credentials: &Credentials) -> Result<(FriendList, Head)> {
        let user = &credentials.user_id;
        let kept = self.inner.kept.lock().await.friend_lists.signed(user);
        let kept_head = kept
            .as_ref()
            .map(|kept| FriendList::read(kept, user))
            .transpose()?;
        let stored = self
            .stored_friends(
                credentials,
                kept_head
                    .as_ref()
                    .map(|(_, head)| head.revision.saturating_sub(1)),
            )
            .await?;
        let Some(mut stored) = stored else {
            return match kept_head {
                Some((list, head)) => self.put_friends(credentials, list, &head, 0).await,
                None => Ok((FriendList::new(user), Head::default())),
            };
        };
        if kept_head
            .as_ref()
            .is_some_and(|(_, head)| stored.revision < head.revision)
        {
            return Err(broken());
        }
        let bundle = self.own_bundle(credentials).await?;
        let own = self.verify_bundle(&bundle, None).await?;
        let removed = self
            .inner
            .pins
            .lock()
            .map_err(|_| Error::Closed)?
            .revoked(user);
        let mut chain = Chain::new(user, &own.devices, &removed);
        if let Some(kept) = kept {
            chain.anchor(kept)?;
        }
        loop {
            let more = !stored.lists.is_empty();
            for signed in stored.lists {
                chain.follow(signed)?;
            }
            if !more || chain.revision() >= stored.revision {
                break;
            }
            stored = self
                .stored_friends(credentials, Some(chain.revision()))
                .await?
                .ok_or(Error::Busy)?;
        }
        match chain.end()? {
            Newest::Signed(list, head, signed) => {
                if kept_head.is_none_or(|(_, kept)| kept != head) {
                    self.keep_friends(credentials, signed).await?;
                }
                Ok((list, head))
            }
            Newest::Resign(list, head) => {
                let expected = head.revision;
                self.put_friends(credentials, list, &head, expected).await
            }
        }
    }

    async fn put_friends(
        &self,
        credentials: &Credentials,
        mut list: FriendList,
        on: &Head,
        expected: u64,
    ) -> Result<(FriendList, Head)> {
        let (signed, head) = list.sign(
            on,
            &credentials.keys.device_id,
            credentials.keys.signing_key(),
        )?;
        credentials.device().tell(Method::PUT, "api/me/friend-list", json!({"expectedRevision":expected,"revision":head.revision,"body":signed.body,"signature":signed.signature}))
            .await?;
        self.keep_friends(credentials, signed).await?;
        Ok((list, head))
    }

    async fn change_friends(
        &self,
        credentials: &Credentials,
        change: impl Fn(&mut FriendList) -> bool,
    ) -> Result<FriendList> {
        let _friends = self.inner.friends_sync.lock().await;
        for _ in 0..3 {
            let (mut list, head) = self.sync_friends_locked(credentials).await?;
            if !change(&mut list) {
                return Ok(list);
            }
            let expected = head.revision;
            match self.put_friends(credentials, list, &head, expected).await {
                Err(Error::Backend { status: 409, .. }) => {}
                result => return result.map(|(list, _)| list),
            }
        }
        Err(Error::Busy)
    }

    pub(super) async fn resign_friends(&self, credentials: &Credentials) -> Result<()> {
        let _friends = self.inner.friends_sync.lock().await;
        let (list, head) = self.sync_friends_locked(credentials).await?;
        if head.revision > 0 {
            let expected = head.revision;
            self.put_friends(credentials, list, &head, expected).await?;
        }
        Ok(())
    }

    pub(super) async fn relist_friends(&self, credentials: &Credentials) -> Result<()> {
        let (friends, requests) = friend_directory(credentials).await?;
        let people = friends
            .iter()
            .chain(requests["outgoing"].as_array().into_iter().flatten())
            .map(|person| {
                Ok((
                    wire::text(person, "userId")?.to_owned(),
                    wire::text(person, "handle")?.to_ascii_lowercase(),
                ))
            })
            .collect::<Result<Vec<_>>>()?;
        self.change_friends(credentials, |list| {
            let before = list.friends.len();
            for (user, handle) in &people {
                list.friends.entry(user.clone()).or_insert_with(|| Friend {
                    handle: handle.clone(),
                    root: None,
                    verified: false,
                });
            }
            list.friends.len() != before
        })
        .await?;
        self.forget_relist()
    }

    pub(super) fn mark_relist(&self, credentials: &Credentials) -> Result<()> {
        Ok(kodosi_os::fs::write_private(
            &self.relist_marker(),
            &relist_mark(credentials),
        )?)
    }

    pub(super) fn forget_relist(&self) -> Result<()> {
        match std::fs::remove_file(self.relist_marker()) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error.into()),
            _ => Ok(()),
        }
    }

    async fn relist_pending(&self, credentials: &Credentials) -> Result<bool> {
        if std::fs::read(self.relist_marker()).ok() != Some(relist_mark(credentials)) {
            return Ok(false);
        }
        let alone = {
            let pins = self.inner.pins.lock().map_err(|_| Error::Closed)?;
            pins.devices(&credentials.user_id)
                .all(|device| *device == credentials.keys.device_id || is_recovery_device(device))
        };
        if !alone {
            self.forget_relist()?;
        }
        Ok(alone)
    }

    fn relist_marker(&self) -> std::path::PathBuf {
        self.inner.config.data_root.join("network/relist-friends")
    }

    async fn friend_bundle(
        &self,
        credentials: &Credentials,
        user_id: &str,
    ) -> Result<IdentityBundle> {
        credentials.account.state().identities.remove(user_id);
        self.tagged_friend_bundle(credentials, user_id, None)
            .await?
            .map(|(bundle, _)| bundle)
            .ok_or_else(|| invalid("The server sent no device identity."))
    }

    async fn tagged_friend_bundle(
        &self,
        credentials: &Credentials,
        user_id: &str,
        known: Option<&str>,
    ) -> Result<Option<(IdentityBundle, String)>> {
        let fresh: Option<(IdentityBundle, String)> = credentials
            .device()
            .changed(
                &format!("api/users/{}/identity", path_segment(user_id)?),
                known,
            )
            .await?;
        credentials.check()?;
        if fresh
            .as_ref()
            .is_some_and(|(bundle, _)| bundle.user_id != user_id)
        {
            return Err(untrusted(
                "Returned device identity belongs to another account.",
            ));
        }
        Ok(fresh)
    }

    async fn recorded_root(
        &self,
        credentials: &Credentials,
        user_id: &str,
    ) -> Result<Option<Root>> {
        let trusted = !credentials.account.identity_changed(user_id);
        Ok(self
            .kept_friends(credentials)
            .await?
            .filter(|_| trusted)
            .and_then(|list| list.friends.get(user_id).and_then(Friend::root)))
    }

    pub(super) async fn friend_identity(
        &self,
        credentials: &Credentials,
        user_id: &str,
    ) -> Result<VerifiedIdentity> {
        let recorded = self.recorded_root(credentials, user_id).await?;
        let kept = credentials
            .account
            .kept_identity(user_id)
            .filter(|kept| recorded == Some(kept.identity.root));
        let fresh = self
            .tagged_friend_bundle(
                credentials,
                user_id,
                kept.as_ref().map(|kept| kept.tag.as_str()),
            )
            .await?;
        let (bundle, tag) = match (fresh, kept) {
            (None, Some(kept)) => {
                credentials
                    .account
                    .keep_identity(user_id, &kept.identity, kept.tag);
                return self.without_blocked_devices(user_id, kept.identity).await;
            }
            (None, None) => return Err(invalid("The server sent no device identity.")),
            (Some(fresh), _) => fresh,
        };
        let root = self.friend_root(credentials, user_id, &bundle).await?;
        if bundle.root()? != root {
            let mut state = credentials.account.state();
            state.identities.remove(user_id);
            let newly = state.changed_friends.insert(user_id.to_owned());
            drop(state);
            if newly {
                self.inner.friends_changed.notify_one();
            }
            return Err(Error::Trust(text!(
                "This friend has a new identity. Trust it in Friends before you share or connect."
            )));
        }
        let verified = self.verify_bundle(&bundle, Some(root)).await?;
        credentials.account.keep_identity(user_id, &verified, tag);
        self.without_blocked_devices(user_id, verified).await
    }

    async fn friend_root(
        &self,
        credentials: &Credentials,
        user_id: &str,
        bundle: &IdentityBundle,
    ) -> Result<Root> {
        let list = match self.kept_friends(credentials).await? {
            Some(list) if list.friends.contains_key(user_id) => list,
            _ => self.sync_friends(credentials).await?.0,
        };
        let friend = list.friends.get(user_id).ok_or_else(|| {
            Error::Trust(text!(
                "Trust the identity of this friend in Friends before you share or connect."
            ))
        })?;
        if let Some(root) = friend.root() {
            return Ok(root);
        }
        let pinned = self
            .inner
            .pins
            .lock()
            .map_err(|_| Error::Closed)?
            .root(user_id);
        let root = match pinned {
            Some(root) => root,
            None => bundle.root()?,
        };
        let recorded = self
            .change_friends(credentials, |list| {
                list.friends
                    .get_mut(user_id)
                    .filter(|friend| friend.root.is_none())
                    .is_some_and(|friend| {
                        friend.root = Some(hex(&root));
                        true
                    })
            })
            .await;
        if let Err(error) = recorded {
            tracing::warn!(%error, "the identity of a friend is fixed on this device only");
        }
        Ok(root)
    }

    #[cfg(feature = "host")]
    pub(super) async fn require_trusted_friends(
        &self,
        credentials: &Credentials,
        users: &BTreeSet<String>,
    ) -> Result<()> {
        if users.is_empty() {
            return Ok(());
        }
        let list = match self.kept_friends(credentials).await? {
            Some(list) if users.iter().all(|user| list.friends.contains_key(user)) => list,
            _ => self.sync_friends(credentials).await?.0,
        };
        shareable(&list, &credentials.account.state().changed_friends, users)
    }

    #[cfg(feature = "host")]
    pub(crate) async fn signed_friend(&self, credentials: &Credentials, user: &str) -> bool {
        if self
            .kept_friends(credentials)
            .await
            .ok()
            .flatten()
            .is_some_and(|list| list.friends.contains_key(user))
        {
            return true;
        }
        if !credentials.account.fetches_for(user) {
            return false;
        }
        self.sync_friends(credentials)
            .await
            .is_ok_and(|(list, _)| list.friends.contains_key(user))
    }

    #[cfg(all(test, feature = "host"))]
    pub(crate) async fn sign_friends(&self, friends: &[&str]) {
        let credentials = self.credentials().unwrap();
        let mut list = FriendList::new(&credentials.user_id);
        for user in friends {
            list.friends.insert(
                (*user).to_owned(),
                Friend {
                    handle: (*user).to_owned(),
                    root: None,
                    verified: false,
                },
            );
        }
        let (signed, _) = list
            .sign(
                &Head::default(),
                &credentials.keys.device_id,
                credentials.keys.signing_key(),
            )
            .unwrap();
        self.keep_friends(&credentials, signed).await.unwrap();
    }

    pub(crate) async fn signed_friends(&self) -> Result<(FriendList, BTreeSet<String>)> {
        let credentials = self.credentials()?;
        let (list, _) = self.sync_friends(&credentials).await?;
        let changed = credentials.account.state().changed_friends.clone();
        Ok((list, changed))
    }

    pub(super) async fn friend_event(&self) -> Result<Value> {
        let credentials = self.credentials()?;
        if !credentials.enrolled {
            return Ok(
                json!({"type":"friends.snapshot","friends":[],"incoming":[],"outgoing":[],"blocked":[]}),
            );
        }
        if self.relist_pending(&credentials).await?
            && let Err(error) = self.relist_friends(&credentials).await
        {
            tracing::warn!(%error, "the friends were not listed again after starting fresh");
        }
        let (friends, requests) = friend_directory(&credentials).await?;
        let blocked: Value = credentials.device().get("api/friends/blocked").await?;
        let (list, _) = self.sync_friends(&credentials).await?;
        let unfixed = {
            let pins = self.inner.pins.lock().map_err(|_| Error::Closed)?;
            friends
                .iter()
                .filter_map(|friend| {
                    let user = friend.get("userId").and_then(Value::as_str)?;
                    let root = list.friends.get(user)?.root();
                    (root.is_none() || pins.root(user).is_some_and(|pinned| Some(pinned) != root))
                        .then(|| user.to_owned())
                })
                .collect::<Vec<_>>()
        };
        for user in &unfixed {
            match self.friend_identity(&credentials, user).await {
                Ok(_) => {
                    credentials.account.state().changed_friends.remove(user);
                }
                Err(error) => tracing::warn!(%error, "the identity of a friend is not fixed yet"),
            }
        }
        let list = self
            .kept_friends(&credentials)
            .await?
            .unwrap_or_else(|| FriendList::new(&credentials.user_id));
        let replaced = {
            let pins = self.inner.pins.lock().map_err(|_| Error::Closed)?;
            friends
                .iter()
                .filter_map(|friend| {
                    let user = friend.get("userId").and_then(Value::as_str)?;
                    let pinned = pins.incarnation(user)?.to_string();
                    (friend.get("identityIncarnationId").and_then(Value::as_str)
                        != Some(pinned.as_str()))
                    .then(|| user.to_owned())
                })
                .collect::<Vec<_>>()
        };
        let changed_friends = {
            let changed = &mut credentials.account.state().changed_friends;
            changed.extend(replaced);
            changed.clone()
        };
        let friends = friends
            .iter()
            .map(|friend| {
                let user = wire::text(friend, "userId")?;
                let record = list.friends.get(user);
                let changed = record.is_none() || changed_friends.contains(user);
                Ok(json!({
                    "userId": user,
                    "handle": record.map_or(wire::text(friend, "handle")?, |record| record.handle.as_str()),
                    "displayName": friend["displayName"],
                    "verified": !changed && record.is_some_and(|record| record.verified),
                    "identityState": if changed { "changed" } else { "fixed" },
                    "inviteNeeded": changed && record.is_none_or(|record| record.verified),
                }))
            })
            .collect::<Result<Vec<_>>>()?;
        Ok(
            json!({"type":"friends.snapshot","friends":friends,"incoming":requests["incoming"],"outgoing":requests["outgoing"],"blocked":blocked}),
        )
    }

    async fn parting_user(
        &self,
        credentials: &Credentials,
        handle: &str,
    ) -> Result<Option<String>> {
        let list = self.sync_friends(credentials).await?.0;
        if let Some((user, _)) = list.by_handle(handle) {
            return Ok(Some(user.clone()));
        }
        let user = self.known_user(credentials, handle).await?;
        if user
            .as_ref()
            .is_some_and(|user| list.friends.contains_key(user))
        {
            return Err(untrusted(
                "The server named another friend for this user name.",
            ));
        }
        Ok(user)
    }

    async fn friend_user(&self, credentials: &Credentials, handle: &str) -> Result<String> {
        self.known_user(credentials, handle)
            .await?
            .ok_or_else(not_a_friend)
    }

    async fn known_user(&self, credentials: &Credentials, handle: &str) -> Result<Option<String>> {
        let (friends, requests) = friend_directory(credentials).await?;
        let listed = |people: Option<&Vec<Value>>| {
            people.into_iter().flatten().find_map(|person| {
                person
                    .get("handle")
                    .and_then(Value::as_str)
                    .filter(|listed| listed.eq_ignore_ascii_case(handle))
                    .and_then(|_| person.get("userId").and_then(Value::as_str))
                    .map(str::to_owned)
            })
        };
        Ok(listed(Some(&friends))
            .or_else(|| listed(requests["outgoing"].as_array()))
            .or_else(|| listed(requests["incoming"].as_array())))
    }

    pub(crate) async fn check_friend_request(&self, handle: &str) -> Result<String> {
        let credentials = self.credentials()?;
        let person: Value = credentials
            .device()
            .ask(
                Method::POST,
                "api/friends/requests",
                json!({"username":handle,"check":true}),
            )
            .await?;
        Ok(wire::id(&person, "userId")?.to_string())
    }

    /// An invite for others that names this person's identity.
    pub(super) async fn friend_invite(&self) -> Result<Value> {
        let credentials = self.credentials()?;
        if !credentials.enrolled {
            return Err(Error::EnrollmentRequired);
        }
        let profile: Value = credentials.person().get("api/me").await?;
        let own = self
            .fetch_identity_with(&credentials, &credentials.user_id)
            .await?;
        let text = invite(wire::text(&profile, "handle")?, &own.root);
        Ok(json!({"qr":qr_code::rows(&text),"text":text}))
    }

    pub(super) async fn report_friend(&self, username: &str, note: &str) -> Result<()> {
        let report = json!({"username":username,"note":note});
        self.credentials()?
            .device()
            .tell(Method::POST, "api/friends/reports", report)
            .await
    }

    /// Changes something between this person and another one, whom the app named by user name.
    /// `person` is the account that the owner agreed to befriend.
    pub(super) async fn change_friend(
        &self,
        command: &Command,
        person: Option<&str>,
    ) -> Result<Done> {
        let credentials = self.credentials()?;
        let mut answer = Value::Null;
        match command {
            Command::Befriend { username, .. } => {
                let user = person.ok_or_else(unsupported)?;
                let befriended = self.befriend(&credentials, username, user).await?;
                answer = json!({ "befriended": befriended });
            }
            Command::AcceptFriend { username, .. } => {
                let user = self.friend_user(&credentials, username).await?;
                self.keep_friend(&credentials, &user, username, None)
                    .await?;
                friend_request(&credentials, "accept", username).await?;
            }
            Command::RejectFriend { username, .. } => {
                friend_request(&credentials, "reject", username).await?;
            }
            Command::CancelFriend { username, .. } => {
                friend_request(&credentials, "cancel", username).await?;
                self.drop_friend(&credentials, username).await?;
            }
            Command::RemoveFriend { username, .. } => {
                let other = self.parting_user(&credentials, username).await?;
                let other = other.ok_or_else(not_a_friend)?;
                self.part(&credentials, &other).await?;
                let path = format!("api/friends/{}", path_segment(username)?);
                let device = credentials.device();
                device.tell(Method::DELETE, &path, Value::Null).await?;
                self.drop_friend(&credentials, username).await?;
            }
            Command::BlockFriend { username, .. } => {
                if let Some(other) = self.parting_user(&credentials, username).await? {
                    self.part(&credentials, &other).await?;
                }
                block(&credentials, Method::PUT, username).await?;
                self.drop_friend(&credentials, username).await?;
            }
            Command::UnblockFriend { username, .. } => {
                block(&credentials, Method::DELETE, username).await?;
            }
            Command::TrustFriend { username, .. } => {
                let (list, _) = self.sync_friends(&credentials).await?;
                let (user, record) = list.trustable(username).ok_or_else(|| {
                    Error::Trust(text!(
                        "Ask this friend for a new invite, and verify their identity with it."
                    ))
                })?;
                let bundle = self.friend_bundle(&credentials, user).await?;
                self.fix_friend(&credentials, user, &bundle, &record.handle, false)
                    .await?;
            }
            Command::VerifyFriend {
                username, invite, ..
            } => {
                let (handle, root) = parse_invite(invite)
                    .ok_or_else(|| Error::Text(text!("This text is not a Kodosi invite.")))?;
                if !handle.eq_ignore_ascii_case(username) {
                    return Err(Error::Trust(text!("This invite is for another person.")));
                }
                let user = self.friend_user(&credentials, username).await?;
                let bundle = self.friend_bundle(&credentials, &user).await?;
                if bundle.root()? != root {
                    return Err(Error::Trust(text!(
                        "This invite is not for the identity that this friend has now. Ask them for a new invite."
                    )));
                }
                self.fix_friend(&credentials, &user, &bundle, &handle, true)
                    .await?;
            }
            _ => return Err(unsupported()),
        }
        let event = NetworkEvent::from(self.friend_event().await?);
        #[cfg(feature = "host")]
        if matches!(
            command,
            Command::RemoveFriend { .. }
                | Command::BlockFriend { .. }
                | Command::TrustFriend { .. }
                | Command::VerifyFriend { .. }
        ) {
            credentials.account.review_access();
        }
        Ok(Done {
            events: vec![event],
            answer: Some(answer),
        })
    }

    /// Ends what this person shares with another one: the sessions of this computer, and the
    /// projects that one of them owns.
    async fn part(&self, credentials: &Credentials, other: &str) -> Result<()> {
        #[cfg(feature = "host")]
        self.exclude_friend(&credentials.account, other).await;
        self.end_projects_with(credentials, other).await
    }

    async fn drop_friend(&self, credentials: &Credentials, handle: &str) -> Result<()> {
        self.change_friends(credentials, |list| {
            let user = list.by_handle(handle).map(|(user, _)| user.clone());
            user.is_some_and(|user| list.friends.remove(&user).is_some())
        })
        .await
        .map(drop)
    }

    /// Trusts the identity that a friend has now, on every device of this person.
    async fn fix_friend(
        &self,
        credentials: &Credentials,
        user: &str,
        bundle: &IdentityBundle,
        handle: &str,
        verified: bool,
    ) -> Result<()> {
        let root = bundle.root()?;
        let friend = Friend {
            handle: handle.to_owned(),
            root: Some(hex(&root)),
            verified,
        };
        self.change_friends(credentials, |list| {
            let before = list.friends.insert(user.to_owned(), friend.clone());
            // Trust without an invite does not take back that this identity was verified.
            before.is_none_or(|before| before.root != friend.root || (verified && before != friend))
        })
        .await?;
        self.verify_bundle(bundle, Some(root)).await?;
        credentials.account.state().changed_friends.remove(user);
        Ok(())
    }

    async fn befriend(
        &self,
        credentials: &Credentials,
        typed: &str,
        user: &str,
    ) -> Result<Befriended> {
        let (handle, root) = match parse_invite(typed) {
            Some((handle, root)) => (handle, Some(root)),
            None => (typed.trim().to_owned(), None),
        };
        let (list, _) = self.sync_friends(credentials).await?;
        if let Some(root) = root
            && list
                .by_handle(&handle)
                .and_then(|(_, friend)| friend.root())
                .is_some_and(|known| known != root)
        {
            return Err(Error::Trust(text!(
                "This invite is for another identity than the one that Kodosi has for this friend."
            )));
        }
        let (_, requests) = friend_directory(credentials).await?;
        let asked = requests["incoming"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|person| person.get("userId").and_then(Value::as_str) == Some(user))
            .map(|person| wire::text(person, "handle"))
            .transpose()?;
        if let Some(asked) = asked {
            self.keep_friend(credentials, user, asked, root).await?;
            friend_request(credentials, "accept", asked).await?;
            return Ok(Befriended::Accepted);
        }
        credentials
            .device()
            .tell(
                Method::POST,
                "api/friends/requests",
                json!({ "userId": user }),
            )
            .await?;
        self.keep_friend(credentials, user, &handle, root).await?;
        Ok(Befriended::Requested)
    }

    async fn keep_friend(
        &self,
        credentials: &Credentials,
        user: &str,
        handle: &str,
        root: Option<Root>,
    ) -> Result<()> {
        self.change_friends(credentials, |list| {
            let mut friend = list.friends.get(user).cloned().unwrap_or_else(|| Friend {
                handle: handle.to_ascii_lowercase(),
                root: None,
                verified: false,
            });
            if let Some(root) = root {
                friend.root = Some(hex(&root));
                friend.verified = true;
            }
            list.friends.insert(user.to_owned(), friend.clone()) != Some(friend)
        })
        .await
        .map(drop)
    }
}

/// The friends of this person, and the requests between them and others.
async fn friend_directory(credentials: &Credentials) -> Result<(Vec<Value>, Value)> {
    let device = credentials.device();
    let friends = device.get("api/friends").await?;
    Ok((friends, device.get("api/friends/requests").await?))
}

async fn friend_request(credentials: &Credentials, action: &str, handle: &str) -> Result<()> {
    let path = format!("api/friends/requests/{}/{action}", path_segment(handle)?);
    let device = credentials.device();
    device.tell(Method::POST, &path, Value::Null).await
}

async fn block(credentials: &Credentials, method: Method, handle: &str) -> Result<()> {
    let path = format!("api/friends/blocked/{}", path_segment(handle)?);
    credentials.device().tell(method, &path, Value::Null).await
}

fn not_a_friend() -> Error {
    Error::Text(text!("This person is not in your friends or requests."))
}

#[cfg(feature = "host")]
impl super::Account {
    /// Whether a person whom this device does not know as a friend is worth another look.
    fn fetches_for(&self, user: &str) -> bool {
        let now = tokio::time::Instant::now();
        let misses = &mut self.state().friend_misses;
        misses.retain(|_, fetched| now.duration_since(*fetched) < MISS_WAIT);
        if misses.contains_key(user) || misses.len() >= MOST_MISSES {
            return false;
        }
        misses.insert(user.to_owned(), now);
        true
    }
}

pub(crate) fn shareable(
    list: &FriendList,
    changed: &BTreeSet<String>,
    users: &BTreeSet<String>,
) -> Result<()> {
    let record = |user: &String| list.friends.get(user);
    if users
        .iter()
        .all(|user| !changed.contains(user) && record(user).is_some())
    {
        Ok(())
    } else if users
        .iter()
        .any(|user| record(user).is_none_or(|friend| friend.verified && changed.contains(user)))
    {
        Err(Error::Trust(text!(
            "Ask this friend for a new invite, and verify their identity with it."
        )))
    } else {
        Err(Error::Trust(text!(
            "Trust the new identity of this friend in Friends before you share."
        )))
    }
}

fn relist_mark(credentials: &Credentials) -> Vec<u8> {
    format!("{} {}", credentials.user_id, credentials.keys.device_id).into_bytes()
}
