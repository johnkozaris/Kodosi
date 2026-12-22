//! The commands for friends and requests.

use serde_json::{Value, json};

use super::{
    arguments::FriendAction,
    link::{Cli, only},
};
use crate::Result;

pub(super) fn command(action: FriendAction) -> Value {
    let (kind, username) = match action {
        FriendAction::List => return json!({"type":"friends.refresh"}),
        FriendAction::Invite => return json!({"type":"friends.invite"}),
        FriendAction::Verify { username, invite } => {
            return json!({"type":"friends.verify","username":username,"invite":invite});
        }
        FriendAction::Add { username } => ("friends.befriend", username),
        FriendAction::Accept { username } => ("friends.request.accept", username),
        FriendAction::Reject { username } => ("friends.request.reject", username),
        FriendAction::Cancel { username } => ("friends.request.cancel", username),
        FriendAction::Remove { username } => ("friends.remove", username),
        FriendAction::Block { username } => ("friends.block", username),
        FriendAction::Unblock { username } => ("friends.unblock", username),
        FriendAction::Trust { username } => ("friends.identity.trust", username),
    };
    json!({"type":kind,"username":username})
}

pub(super) async fn list(cli: &mut Cli) -> Result<Vec<Value>> {
    cli.request(json!({"type":"friends.refresh"})).await?;
    Ok(cli.context.friends.clone())
}

pub(super) fn id(friends: &[Value], reference: &str) -> Result<String> {
    let name = reference.trim_start_matches('@');
    let matches = friends
        .iter()
        .filter(|friend| {
            friend["userId"] == reference
                || friend["handle"]
                    .as_str()
                    .is_some_and(|handle| handle.eq_ignore_ascii_case(name))
        })
        .filter_map(|friend| friend["userId"].as_str())
        .collect::<Vec<_>>();
    only(&matches, "friend", reference, "kodosi friends list").map(str::to_owned)
}
