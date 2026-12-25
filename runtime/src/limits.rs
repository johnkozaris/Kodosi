//! Versions and limits that this device has in common with the server, with other devices and with
//! its apps. Most come from the files in `protocol/`.

include!(concat!(env!("OUT_DIR"), "/protocol_contract.rs"));
pub const MAX_COMMAND_BYTES: usize = 2 * 1024 * 1024;
