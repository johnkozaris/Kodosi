//! Asks a web server: only at a safe address, and with an end to how much it answers.

use reqwest::Url;

use crate::error::network::{Result, invalid};

pub(crate) fn validate_url(url: &Url) -> Result<()> {
    if !url.username().is_empty() || url.password().is_some() || url.fragment().is_some() {
        return Err(invalid(
            "Connection URL must not contain credentials or fragments.",
        ));
    }
    if url.scheme() == "https" {
        return Ok(());
    }
    let loopback = url.host_str().is_some_and(|host| {
        host == "localhost"
            || host
                .parse::<std::net::IpAddr>()
                .is_ok_and(|ip| ip.is_loopback())
    });
    if url.scheme() == "http" && loopback {
        return Ok(());
    }
    Err(invalid(
        "Connections require HTTPS except for a local development server.",
    ))
}

pub(crate) async fn read_bounded(mut response: reqwest::Response, max: usize) -> Result<Vec<u8>> {
    if response
        .content_length()
        .is_some_and(|len| len > max as u64)
    {
        return Err(invalid("Server response exceeds its size limit."));
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        if bytes.len().saturating_add(chunk.len()) > max {
            return Err(invalid("Server response exceeds its size limit."));
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}
