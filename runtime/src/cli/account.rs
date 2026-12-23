//! The commands for the account, and what a person reads about the sign-in.

use serde_json::{Value, json};

use super::{
    arguments::AuthAction,
    link::{Cli, Context, said},
    render::text,
};
use crate::Result;

const KEYCHAIN: &str = if cfg!(target_os = "linux") {
    "keychain"
} else {
    "Keychain"
};

pub(super) async fn run(action: &AuthAction, cli: &mut Cli) -> Result<()> {
    match action {
        AuthAction::Login => {
            let command = json!({"type":"auth.login.start"});
            cli.run(command, |_, context| shown(context)).await
        }
        AuthAction::Logout => {
            let command = json!({"type":"auth.logout"});
            cli.run(command, said("Signed out.")).await
        }
        AuthAction::DeleteAccount => {
            let command = json!({"type":"auth.deleteAccount"});
            cli.run(command, said("The account is deleted.")).await
        }
    }
}

/// What a person has to do first when this device is not approved.
pub(super) fn unapproved(context: &Context) -> Option<String> {
    let auth = context.latest("auth");
    (auth["type"] == "auth.ready" && auth["enrolled"] == false).then(|| shown(context))
}

pub(super) fn shown(context: &Context) -> String {
    let auth = context.latest("auth");
    match auth["type"].as_str() {
        Some("auth.ready") => {}
        Some("auth.restoring") => return restoring(auth),
        _ => return "Not signed in. Sessions on this computer work without an account.\nSign in to use them from your other devices and to share them: kodosi auth login".to_owned(),
    }
    let mut lines = vec![match auth["displayName"].as_str() {
        None | Some("") => "Signed in.".to_owned(),
        Some(name) => format!("Signed in as {name}."),
    }];
    lines.extend(kept(auth));
    if auth["enrolled"] == false {
        lines.push("This device is not approved. Run `kodosi devices link`, `kodosi devices recover`, or `kodosi devices reset` to start fresh.".to_owned());
    }
    lines.join("\n")
}

fn restoring(auth: &Value) -> String {
    match auth["reason"].as_str() {
        Some("offline") => "Kodosi signs in again when it reaches the server.".to_owned(),
        Some("updateRequired") => {
            "Signing in again needs a newer Kodosi. Update Kodosi.".to_owned()
        }
        Some("unreadable") => match auth["credentialStore"].as_str() {
            Some("keychain") => format!(
                "Kodosi cannot open the {KEYCHAIN}, where it keeps your sign-in.\nUnlock the {KEYCHAIN}, or open Kodosi in your desktop session."
            ),
            Some(_) => format!(
                "Kodosi cannot read your sign-in in {}.",
                text(auth, "credentialFolder")
            ),
            None => "Kodosi cannot read your saved sign-in.".to_owned(),
        },
        _ => "Kodosi signs in again when the Kodosi server answers.".to_owned(),
    }
}

fn kept(auth: &Value) -> Option<String> {
    let folder = text(auth, "credentialFolder");
    Some(match auth["credentialStore"].as_str()? {
        "keychain" if cfg!(target_os = "linux") => {
            "Kodosi keeps your sign-in in the keychain (Secret Service).".to_owned()
        }
        "keychain" => "Kodosi keeps your sign-in in the Keychain.".to_owned(),
        "protectedFile" => {
            format!(
                "Kodosi keeps your sign-in in files that Windows protects for you, in {folder}."
            )
        }
        "privateFile" => format!("Kodosi keeps your sign-in in private files in {folder}."),
        _ => return None,
    })
}
