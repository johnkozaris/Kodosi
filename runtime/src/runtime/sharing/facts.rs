//! What is known about the people whom a request gives access.

use std::collections::{BTreeMap, BTreeSet};

use uuid::Uuid;

use super::{super::Runtime, Origin, shown};
use crate::{
    Command, Error, EventBody, Result,
    identity::friends::{FriendList, parse_invite},
    network::{BackendClient, ProjectMember, RemoteSession},
    protocol::{FriendEntry, FriendRequestEntry, parse_id, short_id},
    text::Text,
};

#[derive(Default)]
pub(in crate::runtime) struct Facts {
    pub(in crate::runtime) friends: Option<Friends>,
    pub(in crate::runtime) terminals: Option<Vec<RemoteSession>>,
    pub(in crate::runtime) members: Members,
    pub(in crate::runtime) device: Option<std::result::Result<String, Text>>,
    pub(in crate::runtime) account: Option<std::result::Result<String, Text>>,
}

pub(in crate::runtime) struct Friends {
    pub(in crate::runtime) list: FriendList,
    pub(in crate::runtime) changed: BTreeSet<String>,
}

#[derive(Default)]
pub(super) struct Needs {
    friends: bool,
    terminals: bool,
    projects: BTreeSet<Uuid>,
    holding: Option<Vec<Uuid>>,
    names: bool,
    code: Option<String>,
    named: Option<Named>,
}

pub(in crate::runtime) struct Named {
    pub(in crate::runtime) handle: String,
    pub(in crate::runtime) listed: Option<String>,
}

#[derive(Default)]
pub(in crate::runtime) struct Membership {
    pub(in crate::runtime) verified: Option<BTreeSet<String>>,
    pub(in crate::runtime) listed: Vec<ProjectMember>,
}

pub(in crate::runtime) type Members = BTreeMap<Uuid, Membership>;

pub(super) struct Spot {
    pub(super) project: Option<Uuid>,
    pub(super) people: Vec<String>,
}

#[derive(Default)]
pub(super) struct Directory {
    friends: Vec<FriendEntry>,
    incoming: Vec<FriendRequestEntry>,
    outgoing: Vec<FriendRequestEntry>,
}

impl Directory {
    fn people(&self) -> impl Iterator<Item = (&str, &str, &str)> {
        let friends = self.friends.iter().map(|friend| {
            (
                friend.user_id.as_str(),
                friend.handle.as_str(),
                friend.display_name.as_str(),
            )
        });
        let requests = self.incoming.iter().chain(&self.outgoing).map(|request| {
            (
                request.user_id.as_str(),
                request.handle.as_str(),
                request.display_name.as_str(),
            )
        });
        friends.chain(requests)
    }

    fn about(&self, user: &str) -> Option<(&str, &str)> {
        self.people()
            .find(|(id, ..)| *id == user)
            .map(|(_, handle, name)| (handle, name))
    }

    fn account(&self, handle: &str) -> Option<&str> {
        self.people()
            .find(|(_, listed, _)| listed.eq_ignore_ascii_case(handle))
            .map(|(id, ..)| id)
    }

    pub(super) fn asked_by(&self, handle: &str) -> bool {
        self.incoming
            .iter()
            .any(|request| request.handle.eq_ignore_ascii_case(handle))
    }
}

impl Runtime {
    pub(super) fn needs(&self, command: &Command, origin: Origin) -> Result<Option<Needs>> {
        let mut needs = Needs::default();
        match command {
            Command::ShareSession { .. } => {
                let me = self.scope.user.as_deref().unwrap_or_default();
                if self.added(command, me)?.is_empty() {
                    return Ok(None);
                }
                needs.friends = true;
            }
            Command::AttachSession {
                project_id: Some(project),
                ..
            } => {
                needs.friends = true;
                needs.terminals = !self.hosts(&self.command_session(command)?);
                needs.projects.insert(parse_id(project)?);
            }
            Command::CreateSession {
                project_id: Some(project),
                ..
            } => {
                needs.friends = true;
                needs.projects.insert(parse_id(project)?);
            }
            Command::InviteProject { .. } => {
                needs.friends = true;
                needs.terminals = true;
            }
            Command::Befriend { .. }
            | Command::AcceptFriend { .. }
            | Command::VerifyFriend { .. }
            | Command::TrustFriend { .. } => {
                needs.friends = true;
                needs.terminals = true;
                needs.holding = Some(self.local_projects());
                needs.names = !matches!(command, Command::TrustFriend { .. });
                if let Command::Befriend { username, .. } = command {
                    let handle = invited(username).0;
                    needs.named = Some(Named {
                        listed: self.directory().account(&handle).map(str::to_owned),
                        handle,
                    });
                }
            }
            Command::ApproveDevice { code, .. } if origin == Origin::Command => {
                needs.code = Some(code.clone());
            }
            _ => return Ok(None),
        }
        Ok(Some(needs))
    }

    pub(super) fn friend_named(&self, facts: &Facts, handle: &str) -> String {
        facts
            .friends
            .as_ref()
            .and_then(|friends| friends.list.by_handle(handle))
            .map_or_else(
                || called(handle, None),
                |(user, _)| person(facts, &self.directory(), user),
            )
    }

    pub(super) fn reached(&self, facts: &Facts, who: impl Fn(&String) -> bool) -> bool {
        let Some(spots) = self.spots(facts) else {
            return true;
        };
        spots.iter().any(|spot| {
            spot.people.iter().any(&who)
                || spot.project.is_some_and(|project| {
                    facts
                        .members
                        .get(&project)
                        .and_then(|membership| membership.verified.as_ref())
                        .is_none_or(|verified| verified.iter().any(&who))
                })
        })
    }

    pub(super) fn placement(&self, id: Uuid, facts: &Facts) -> Option<Spot> {
        self.spot_here(id).or_else(|| {
            facts
                .terminals
                .as_ref()?
                .iter()
                .find(|terminal| terminal.id == id)
                .map(listed_spot)
        })
    }

    #[cfg(feature = "host")]
    fn spot_here(&self, id: Uuid) -> Option<Spot> {
        self.local.get(&id).map(|local| local_spot(&local.entry))
    }

    #[cfg(not(feature = "host"))]
    const fn spot_here(&self, _id: Uuid) -> Option<Spot> {
        None
    }

    pub(super) fn spots(&self, facts: &Facts) -> Option<Vec<Spot>> {
        let others = facts
            .terminals
            .as_ref()?
            .iter()
            .filter(|terminal| !self.hosts(&terminal.id))
            .map(listed_spot);
        #[cfg(feature = "host")]
        let others = others.chain(self.local.values().map(|local| local_spot(&local.entry)));
        Some(others.collect())
    }

    pub(super) fn holding(&self, facts: &Facts) -> Option<BTreeMap<Uuid, usize>> {
        let mut holding = BTreeMap::new();
        for project in self
            .spots(facts)?
            .into_iter()
            .filter_map(|spot| spot.project)
        {
            *holding.entry(project).or_default() += 1;
        }
        Some(holding)
    }

    #[cfg(feature = "host")]
    fn local_projects(&self) -> Vec<Uuid> {
        self.local
            .values()
            .filter_map(|local| Uuid::parse_str(local.entry.project_id.as_deref()?).ok())
            .collect()
    }

    #[cfg(not(feature = "host"))]
    const fn local_projects(&self) -> Vec<Uuid> {
        Vec::new()
    }

    pub(super) fn directory(&self) -> Directory {
        let snapshot = self.cached_events.get("friends.snapshot").cloned();
        let Some(Ok(EventBody::FriendsSnapshot {
            friends,
            incoming,
            outgoing,
            ..
        })) = snapshot.map(EventBody::new)
        else {
            return Directory::default();
        };
        Directory {
            friends,
            incoming,
            outgoing,
        }
    }

    pub(super) fn project_label(&self, id: &str) -> String {
        self.project_name(id)
            .map_or_else(|| short_id(id).to_owned(), |name| shown(&name))
    }
}

pub(super) async fn read_facts(network: &BackendClient, needs: Needs) -> Facts {
    let friends = if needs.friends {
        network
            .signed_friends()
            .await
            .inspect_err(|error| {
                tracing::info!(%error, "this device could not read the signed friend list");
            })
            .ok()
            .map(|(list, changed)| Friends { list, changed })
    } else {
        None
    };
    let terminals = if needs.terminals {
        network
            .listed_terminals()
            .await
            .inspect_err(|error| {
                tracing::info!(%error, "this device could not read the terminals of the account");
            })
            .ok()
    } else {
        None
    };
    let mut projects = needs.projects;
    if let Some(local) = needs.holding {
        projects.extend(local);
        projects.extend(
            terminals
                .iter()
                .flatten()
                .filter_map(|terminal| terminal.project_id),
        );
    }
    let members = members_of(network, projects, needs.names).await;
    let device = match needs.code {
        Some(code) => Some(
            network
                .link_label(&code)
                .await
                .map_err(|error| error.text()),
        ),
        None => None,
    };
    let account = match needs.named {
        Some(named) => Some(account_of(network, named, friends.as_ref(), &members).await),
        None => None,
    };
    Facts {
        friends,
        terminals,
        members,
        device,
        account,
    }
}

pub(in crate::runtime) async fn account_of(
    network: &BackendClient,
    named: Named,
    friends: Option<&Friends>,
    members: &Members,
) -> std::result::Result<String, Text> {
    let signed = friends
        .and_then(|friends| friends.list.by_handle(&named.handle))
        .map(|(user, _)| user.clone());
    let member = || {
        members.values().find_map(|membership| {
            let verified = membership.verified.as_ref()?;
            membership
                .listed
                .iter()
                .find(|member| {
                    member.handle.eq_ignore_ascii_case(&named.handle)
                        && verified.contains(&member.user_id)
                })
                .map(|member| member.user_id.clone())
        })
    };
    match signed.or(named.listed).or_else(member) {
        Some(user) => Ok(user),
        None => network
            .check_friend_request(&named.handle)
            .await
            .map_err(|error| Error::from(error).text()),
    }
}

async fn members_of(network: &BackendClient, projects: BTreeSet<Uuid>, names: bool) -> Members {
    let mut members = Members::new();
    for project in projects {
        let verified = network
            .verified_members(project)
            .await
            .unwrap_or_else(|error| {
                tracing::info!(%error, "this device could not verify the people of a project");
                None
            });
        let listed = if names {
            network.project_members(project).await.unwrap_or_default()
        } else {
            Vec::new()
        };
        members.insert(project, Membership { verified, listed });
    }
    members
}

#[cfg(feature = "host")]
fn local_spot(entry: &crate::protocol::SessionEntry) -> Spot {
    Spot {
        project: entry
            .project_id
            .as_deref()
            .and_then(|project| Uuid::parse_str(project).ok()),
        people: entry.shared_with.clone(),
    }
}

fn listed_spot(terminal: &RemoteSession) -> Spot {
    Spot {
        project: terminal.project_id,
        people: terminal.shared_with.clone(),
    }
}

/// Anyone can choose any display name, so only a signed friend's name appears beside the handle.
pub(super) fn person(facts: &Facts, directory: &Directory, user: &str) -> String {
    let signed = facts
        .friends
        .as_ref()
        .and_then(|friends| friends.list.friends.get(user));
    match (signed, directory.about(user)) {
        (Some(friend), about) => called(&friend.handle, about.map(|(_, name)| name)),
        (None, Some((handle, _))) => called(handle, None),
        (None, None) => short_id(user).to_owned(),
    }
}

fn called(handle: &str, name: Option<&str>) -> String {
    let handle = shown(handle);
    name.map(shown)
        .filter(|name| !name.is_empty() && !name.eq_ignore_ascii_case(&handle))
        .map_or_else(
            || format!("@{handle}"),
            |name| format!("{name} (@{handle})"),
        )
}

pub(super) fn invited(username: &str) -> (String, Option<crate::identity::pins::Root>) {
    parse_invite(username).map_or_else(
        || (username.trim().to_ascii_lowercase(), None),
        |(handle, root)| (handle, Some(root)),
    )
}
