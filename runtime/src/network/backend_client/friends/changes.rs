//! What a person changes between them and another one.

use super::{super::*, *};
use crate::identity::friends::{invite, parse_invite};
use crate::protocol::Befriended;

impl BackendClient {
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
    pub(in super::super) async fn friend_invite(&self) -> Result<Value> {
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

    pub(in super::super) async fn report_friend(&self, username: &str, note: &str) -> Result<()> {
        let report = json!({"username":username,"note":note});
        self.credentials()?
            .device()
            .tell(Method::POST, "api/friends/reports", report)
            .await
    }

    /// Changes something between this person and another one, whom the app named by user name.
    /// `person` is the account that the owner agreed to befriend.
    pub(in super::super) async fn change_friend(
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
