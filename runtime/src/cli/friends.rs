//! The commands for friends and requests.

use serde_json::{Value, json};

use super::{
    account,
    arguments::FriendAction,
    link::{Cli, Context, only},
    render::{rows, text, titled},
};
use crate::Result;

pub(super) async fn run(action: FriendAction, cli: &mut Cli) -> Result<()> {
    let to = |kind: &str, username: String| json!({"type":kind,"username":username});
    let command = match action {
        FriendAction::List => {
            listed(cli).await?;
            let friends = cli.context.latest("friends.snapshot");
            let words = account::unapproved(&cli.context).unwrap_or_else(|| shown(friends));
            return cli.show(friends, &words);
        }
        FriendAction::Invite => json!({"type":"friends.invite"}),
        FriendAction::Verify { username, invite } => {
            json!({"type":"friends.verify","username":username,"invite":invite})
        }
        FriendAction::Add { username } => to("friends.befriend", username),
        FriendAction::Accept { username } => to("friends.request.accept", username),
        FriendAction::Reject { username } => to("friends.request.reject", username),
        FriendAction::Cancel { username } => to("friends.request.cancel", username),
        FriendAction::Remove { username } => to("friends.remove", username),
        FriendAction::Block { username } => to("friends.block", username),
        FriendAction::Unblock { username } => to("friends.unblock", username),
        FriendAction::Trust { username } => to("friends.identity.trust", username),
    };
    let words = |event: &Value, context: &Context| {
        if let Some(first) = account::unapproved(context) {
            return first;
        }
        if let Some(invite) = event["text"].as_str() {
            return invite.to_owned();
        }
        let friends = shown(context.latest("friends.snapshot"));
        match event["befriended"].as_str() {
            Some("accepted") => format!("You accepted their friend request.\n{friends}"),
            Some(_) => format!("Your friend request is sent.\n{friends}"),
            None => friends,
        }
    };
    cli.run(command, words).await
}

/// The ID of the friend that a person names, from a new list.
pub(super) async fn id(cli: &mut Cli, reference: &str) -> Result<String> {
    listed(cli).await?;
    find(cli.context.latest("friends.snapshot"), reference)
}

pub(super) async fn listed(cli: &mut Cli) -> Result<()> {
    cli.request(json!({"type":"friends.refresh"}))
        .await
        .map(drop)
}

pub(super) fn find(snapshot: &Value, reference: &str) -> Result<String> {
    let name = reference.trim_start_matches('@');
    let matches = rows(snapshot, "friends").filter(|friend| {
        let handle = friend["handle"].as_str();
        friend["userId"] == reference
            || handle.is_some_and(|handle| handle.eq_ignore_ascii_case(name))
    });
    let matches: Vec<_> = matches
        .filter_map(|friend| friend["userId"].as_str())
        .collect();
    only(&matches, "friend", reference, "kodosi friends list").map(str::to_owned)
}

fn shown(snapshot: &Value) -> String {
    let friends = rows(snapshot, "friends").map(|friend| {
        let handle = text(friend, "handle");
        let state = if friend["inviteNeeded"] == true {
            format!("identity changed: kodosi friends verify {handle} <their invite>")
        } else if friend["identityState"] == "changed" {
            format!("identity changed: kodosi friends trust {handle}")
        } else if friend["verified"] == true {
            "verified".to_owned()
        } else {
            "not verified".to_owned()
        };
        [handle, text(friend, "displayName"), state]
    });
    let friends = titled(["FRIEND", "NAME", "STATE"], friends);
    let mut lines = vec![friends.unwrap_or_else(|| {
        "No friends. Add one: kodosi friends add <username or invite>".to_owned()
    })];
    for (key, title, hint) in [
        ("incoming", "Requests to you", "kodosi friends accept"),
        ("outgoing", "Requests from you", "kodosi friends cancel"),
        ("blocked", "Blocked", "kodosi friends unblock"),
    ] {
        let handles: Vec<_> = rows(snapshot, key)
            .map(|person| text(person, "handle"))
            .collect();
        if !handles.is_empty() {
            let handles = handles.join(", ");
            lines.push(format!("{title}: {handles} ({hint} <username>)"));
        }
    }
    lines.join("\n")
}
