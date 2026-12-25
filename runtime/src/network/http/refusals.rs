//! The words for what the server refuses.

use serde_json::Value;

use crate::text::Text;

/// What a person reads when the server refused.
pub(super) fn message(status: u16, body: &Value) -> Text {
    let said = || body.get("error").and_then(Value::as_str).and_then(known);
    match status {
        404 => said().unwrap_or_else(|| text!("That no longer exists on the Kodosi server.")),
        429 => said().unwrap_or_else(|| text!("Too many requests. Wait a minute and try again.")),
        500..=599 => text!("The Kodosi server had a problem. Try again in a moment."),
        _ => words_of(body)
            .unwrap_or_else(|| text!("The Kodosi server could not complete the request.")),
    }
}

/// The words of a refusal in the language of the person, if the server gave any.
pub(crate) fn words_of(body: &Value) -> Option<Text> {
    if let (Some(limit), Some(most)) = (
        body.get("limit").and_then(Value::as_str),
        body.get("most").and_then(Value::as_u64),
    ) && let Some(text) = plan_limit(limit, most)
    {
        return Some(text);
    }
    let words: String = body.get("error")?.as_str()?.chars().take(512).collect();
    if words.is_empty() {
        return None;
    }
    Some(known(&words).unwrap_or_else(|| Text::plain(words)))
}

fn known(words: &str) -> Option<Text> {
    refusals().into_iter().find(|text| text.words() == words)
}

fn plan_limit(limit: &str, most: u64) -> Option<Text> {
    Some(match limit {
        "projects" => text!(
            "You own the most projects that you can own ({most}). Delete a project to make a new one.",
            most = most
        ),
        "projectPeople" => text!(
            "This project has the most people that it can have ({most}), with its open invitations.",
            most = most
        ),
        "sharePeople" => text!(
            "You chose more people than a session can have ({most}).",
            most = most
        ),
        "friends" => text!(
            "You have the most friends that you can have ({most}). Remove a friend first.",
            most = most
        ),
        "friendRequests" => text!(
            "You have the most open friend requests that you can have ({most}). Wait for an answer, or cancel a request.",
            most = most
        ),
        "devices" => text!(
            "This account has the most devices that it can have ({most}). Remove a device in Settings on one of your devices, then try again.",
            most = most
        ),
        "devicesRecovering" => text!(
            "This account has the most devices that it can have ({most}). Remove a device in Settings on one of your devices, then try again. If you have no other device, start fresh on this device.",
            most = most
        ),
        _ => return None,
    })
}

/// Every sentence with which the server refuses something that a person can ask for.
fn refusals() -> Vec<Text> {
    vec![
        text!("An existing trusted device must approve this device."),
        text!("Another Kodosi account has this user name."),
        text!("Approve this device before you use shared sessions."),
        text!("Choose another person."),
        text!("Delete your account on the account page of the sign-in service."),
        text!("Invalid device code."),
        text!("Invite an accepted friend."),
        text!("Leave a project before you join or make another."),
        text!("Leave the project to leave its shared sessions."),
        text!("No Kodosi account has this user name."),
        text!("Only the computer that hosts a session can add it."),
        text!("Only the computer that hosts this session can change it."),
        text!("Only the owner can change this session."),
        text!("Refresh the project before changing its members."),
        text!("Remove the current recovery key first."),
        text!("Project keys changed; refresh before posting."),
        text!("Project keys changed; refresh before retrying."),
        text!("Project membership changed; refresh before retrying."),
        text!("Share a session only with accepted friends."),
        text!("Sign in again to delete your account."),
        text!("Sign in again to start fresh on this device."),
        text!("That computer is busy. Try again in a moment."),
        text!("That computer is not online."),
        text!("The Kodosi server is busy. Open the session again in a moment."),
        text!("The approval has already changed."),
        text!("The connection is too slow."),
        text!("The current state changed; refresh before retrying."),
        text!("The device challenge expired or was already used."),
        text!("The device connection closed."),
        text!("The friend list changed on another device."),
        text!("The project devices changed. Refresh before retrying."),
        text!("The project signing device changed."),
        text!("A project member's identity changed."),
        text!("The list of devices changed. Refresh before retrying."),
        text!("The device proof is expired or dated in the future."),
        text!("The session's computer is offline."),
        text!("The owner cannot leave the project. Delete it instead."),
        text!("The requested change conflicts with current state."),
        text!("The project has reached its item limit."),
        text!("This session's project changed; refresh before retrying."),
        text!("The server could not check this session; try again."),
        text!("The server has reached its limit of session connections."),
        text!("The sharing of this session changed; refresh before retrying."),
        text!("The sign-in service gave no user name that Kodosi can use."),
        text!("There are too many sessions to list."),
        text!("This Kodosi account was deleted."),
        text!("This account has no recovery key."),
        text!("This device was removed."),
        text!("This invitation is no longer available."),
        text!("This operation is not authorized."),
        text!("This person does not take friend requests from you."),
        text!("This person has the most friends that they can have."),
        text!("This person has too many open friend requests. Try again later."),
        text!("This person has too many open project invitations."),
        text!(
            "This project is full, because its tasks and repositories use all of its space. Make a new project to continue."
        ),
        text!("This project item changed; refresh before retrying."),
        text!("This session is no longer available."),
        text!("This session is not shared with you."),
        text!(
            "This session is shared with its project. Remove it from the project to share it with friends."
        ),
        text!("This session was replaced."),
        text!("Too many connected participants."),
        text!("Too many device connections."),
        text!(
            "Too many of your sessions wait to close on offline computers. Remove the computers that do not come back."
        ),
        text!("Too many open views."),
        text!("Too many pending device approvals."),
        text!("Unblock this person first."),
        text!("You can delete only your own messages."),
        text!("You cannot leave your own session."),
        text!("You have too many sessions."),
        text!("You tried too many user names. You can try another one in 30 minutes."),
    ]
}
