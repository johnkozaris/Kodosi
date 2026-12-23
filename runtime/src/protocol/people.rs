//! The account, its devices, friends and projects.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum SignInBrowser {
    System,
    App,
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum AuthRequiredReason {
    SignedOut,
    Expired,
    Cancelled,
    AccountDeleted,
    AccountBanned,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum AuthRestoringReason {
    Offline,
    Unavailable,
    UpdateRequired,
    Unreadable,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum CredentialStore {
    Keychain,
    ProtectedFile,
    PrivateFile,
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DeviceEntry {
    pub device_id: String,
    pub label: String,
    pub cert_issued_at_ms: i64,
    pub recovery_key: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DeviceReset {
    pub reset_id: String,
    pub device_label: String,
    pub this_device: bool,
    pub ready_at_ms: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "lowercase")]
pub enum DeviceLinkOutcome {
    Approved,
    Cancelled,
    Expired,
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DeviceLinkRequest {
    pub request_id: String,
    pub device_label: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FriendEntry {
    pub user_id: String,
    pub handle: String,
    pub display_name: String,
    pub verified: bool,
    pub identity_state: FriendIdentityState,
    pub invite_needed: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "lowercase")]
pub enum FriendIdentityState {
    Fixed,
    Changed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum Befriended {
    Accepted,
    Requested,
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FriendRequestEntry {
    pub user_id: String,
    pub handle: String,
    pub display_name: String,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BlockedEntry {
    pub user_id: String,
    pub handle: String,
    pub display_name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ProjectEntry {
    pub id: String,
    pub name: String,
    pub owner_user_id: String,
    #[serde(default)]
    pub unread: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ProjectInvitationEntry {
    pub id: String,
    pub project_id: String,
    pub project_name: String,
    pub inviter_user_id: String,
    pub inviter_name: String,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ProjectMemberEntry {
    pub user_id: String,
    pub handle: String,
    pub display_name: String,
    pub is_owner: bool,
    #[serde(default)]
    pub friend_only_terminals: u32,
}
