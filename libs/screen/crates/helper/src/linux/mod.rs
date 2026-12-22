mod away;
mod capture;
mod clipboard;
mod drawing;
mod frames;
mod hand;
mod input;
mod keymap;
mod lent;
mod notice;
mod params;
mod portal;
mod typing;
mod wayland;
mod x11;

use std::{path::PathBuf, sync::Arc, time::Duration};

use tokio::sync::watch;

const FIRST_LOOK: Duration = Duration::from_secs(3);
const CALL_LIMIT: Duration = Duration::from_secs(10);

async fn connect(bus: zbus::connection::Builder<'_>) -> Option<zbus::Connection> {
    tokio::time::timeout(FIRST_LOOK, bus.method_timeout(CALL_LIMIT).build())
        .await
        .ok()?
        .ok()
}

pub(crate) fn run() {
    let mut arguments = std::env::args_os().skip(1);
    let (mut grant, mut x11, mut virtual_screen) = (None, None, false);
    while let Some(argument) = arguments.next() {
        if argument == "--grant" {
            grant = arguments.next().map(PathBuf::from);
        } else if argument == "--x11" {
            let server = arguments.next();
            x11 = server.and_then(|server| x11::Server::parse(server.to_str()?));
        } else if argument == "--virtual" {
            virtual_screen = true;
        }
    }
    let (places, moves) = watch::channel(None);
    let places = Arc::new(places);
    crate::common::run(moves, async move |say| {
        if let Some(server) = x11 {
            x11::serve(say, places, server, virtual_screen).await;
        } else if let Some(grant) = grant {
            tokio::task::LocalSet::new()
                .run_until(wayland::serve(say, places, grant))
                .await;
        }
    });
}
