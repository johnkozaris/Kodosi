mod virtual_screen;

use std::{
    collections::{BTreeMap, HashSet},
    ffi::OsString,
    os::{
        fd::OwnedFd,
        unix::{ffi::OsStringExt, fs::MetadataExt, net::UnixStream},
    },
    path::{Path, PathBuf},
};

use rustix::{
    net::{AddressFamily, SocketAddrUnix, SocketFlags, SocketType, UCred},
    process::{Pid, Uid},
};
use tokio::process::Command;

use virtual_screen::InstalledDesktop;
pub(crate) use virtual_screen::{Kept, Showing};

const VARIABLES: [&str; 8] = [
    "DISPLAY",
    "XAUTHORITY",
    "WAYLAND_DISPLAY",
    "XDG_RUNTIME_DIR",
    "XDG_SESSION_TYPE",
    "XDG_CURRENT_DESKTOP",
    "XDG_SESSION_ID",
    "DBUS_SESSION_BUS_ADDRESS",
];

const X11_SOCKETS: &str = "/tmp/.X11-unix";

const LOGIN_SESSIONS: &str = "/run/systemd/sessions";

const PROCESSES: &str = "/proc";

const VIRTUAL_SCREEN: &str = "KODOSI_VIRTUAL_SCREEN";

pub enum Screen {
    Display(Desktop),
    Virtual(InstalledDesktop),
}

impl Screen {
    pub fn find() -> Option<Self> {
        Desktop::find()
            .map(Self::Display)
            .or_else(|| InstalledDesktop::find().map(Self::Virtual))
    }
}

struct Places {
    sockets: PathBuf,
    sessions: PathBuf,
    processes: PathBuf,
}

impl Places {
    fn computer() -> Self {
        Self {
            sockets: PathBuf::from(X11_SOCKETS),
            sessions: PathBuf::from(LOGIN_SESSIONS),
            processes: PathBuf::from(PROCESSES),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Desktop {
    x11: Option<UCred>,
    variables: Vec<(&'static str, OsString)>,
}

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WindowLogin {
    display: u32,
    server: (i32, u32),
    authority: Option<PathBuf>,
    runtime: Option<PathBuf>,
    bus: Option<OsString>,
    pub desktop: Option<String>,
}

impl WindowLogin {
    pub fn enter(&self, command: &mut Command) -> bool {
        let Some(peer) = x_server(Path::new(X11_SOCKETS), self.display) else {
            return false;
        };
        if (peer.pid.as_raw_pid(), peer.uid.as_raw()) != self.server {
            return false;
        }
        for name in VARIABLES {
            command.env_remove(name);
        }
        command
            .env("DISPLAY", format!(":{}", self.display))
            .env("XDG_SESSION_TYPE", "x11");
        if let Some(path) = &self.authority {
            command.env("XAUTHORITY", path);
        }
        if let Some(path) = &self.runtime {
            command.env("XDG_RUNTIME_DIR", path);
        }
        if let Some(address) = &self.bus {
            command.env("DBUS_SESSION_BUS_ADDRESS", address);
        }
        if let Some(desktop) = &self.desktop {
            command.env("XDG_CURRENT_DESKTOP", desktop);
        }
        true
    }
}

impl Desktop {
    pub(crate) fn window_login(&self) -> Option<WindowLogin> {
        let peer = self.x11?;
        let variable = |key| {
            self.variables
                .iter()
                .find(|(name, _)| *name == key)
                .map(|(_, v)| v.clone())
        };
        Some(WindowLogin {
            display: local_display(variable("DISPLAY")?.to_str()?)?,
            server: (peer.pid.as_raw_pid(), peer.uid.as_raw()),
            authority: variable("XAUTHORITY").map(PathBuf::from).or_else(|| {
                std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".Xauthority"))
            }),
            runtime: variable("XDG_RUNTIME_DIR").map(PathBuf::from),
            bus: variable("DBUS_SESSION_BUS_ADDRESS"),
            desktop: variable("XDG_CURRENT_DESKTOP")
                .and_then(|name| name.into_string().ok())
                .filter(|name| !name.trim().is_empty()),
        })
    }

    fn find() -> Option<Self> {
        let places = Places::computer();
        let own = VARIABLES
            .into_iter()
            .filter_map(|name| Some((name, std::env::var_os(name)?)))
            .collect();
        Self::of(own, false, &places).or_else(|| Self::of_another_program(&places))
    }

    pub const fn on_x11(&self) -> bool {
        self.x11.is_some()
    }

    fn enter(&self, command: &mut Command) {
        for name in VARIABLES {
            command.env_remove(name);
        }
        command.envs(self.variables.iter().map(|(name, value)| (name, value)));
    }

    pub(crate) fn enter_helper(&self, helper: &mut Command) {
        self.enter(helper);
        if let Some(server) = self.x11 {
            helper.arg("--x11").arg(format!(
                "{}:{}",
                server.pid.as_raw_pid(),
                server.uid.as_raw()
            ));
        }
    }

    fn of(
        variables: BTreeMap<&'static str, OsString>,
        named: bool,
        places: &Places,
    ) -> Option<Self> {
        if named
            && variables
                .get("XDG_CURRENT_DESKTOP")
                .is_none_or(|name| name.is_empty())
        {
            return None;
        }
        if let Some(display) = variables.get("WAYLAND_DISPLAY") {
            let display = PathBuf::from(display);
            let compositor = if display.is_absolute() {
                display
            } else {
                variables
                    .get("XDG_RUNTIME_DIR")
                    .cloned()
                    .or_else(|| std::env::var_os("XDG_RUNTIME_DIR"))
                    .map_or_default(PathBuf::from)
                    .join(display)
            };
            return UnixStream::connect(compositor).is_ok().then(|| Self {
                x11: None,
                variables: variables.into_iter().collect(),
            });
        }
        if variables
            .get("XDG_SESSION_TYPE")
            .is_some_and(|session| session == "wayland")
        {
            return None;
        }
        let number = local_display(variables.get("DISPLAY")?.to_str()?)?;
        let server = x_server(&places.sockets, number)?;
        of_account(&server, rustix::process::getuid(), number, places).then(|| Self {
            x11: Some(server),
            variables: variables.into_iter().collect(),
        })
    }

    fn of_another_program(places: &Places) -> Option<Self> {
        let person = std::fs::metadata(places.processes.join("self")).ok()?.uid();
        let mut tried = HashSet::new();
        std::fs::read_dir(&places.processes)
            .ok()?
            .flatten()
            .find_map(|program| {
                program.file_name().to_str()?.parse::<u32>().ok()?;
                if program.metadata().ok()?.uid() != person {
                    return None;
                }
                let environment = std::fs::read(program.path().join("environ")).ok()?;
                let variables = variables_of(&environment);
                if !tried.insert(variables.clone()) {
                    return None;
                }
                Self::of(variables, true, places)
            })
    }

    fn of_virtual_screen(number: u32, authority: &Path, names: Option<&str>) -> Self {
        let mut variables = vec![
            ("DISPLAY", OsString::from(format!(":{number}"))),
            ("XAUTHORITY", authority.as_os_str().to_owned()),
            ("XDG_SESSION_TYPE", OsString::from("x11")),
        ];
        variables.extend(names.map(|names| ("XDG_CURRENT_DESKTOP", OsString::from(names))));
        variables
            .extend(std::env::var_os("XDG_RUNTIME_DIR").map(|folder| ("XDG_RUNTIME_DIR", folder)));
        Self {
            x11: None,
            variables,
        }
    }
}

fn local_display(display: &str) -> Option<u32> {
    let (host, rest) = display.split_once(':')?;
    if !host.is_empty() && host != "unix" {
        return None;
    }
    rest.split('.').next()?.parse().ok()
}

fn x_server(sockets: &Path, number: u32) -> Option<UCred> {
    let address = SocketAddrUnix::new(sockets.join(format!("X{number}"))).ok()?;
    rustix::net::sockopt::socket_peercred(reach(&address).ok()?).ok()
}

fn reach(address: &SocketAddrUnix) -> rustix::io::Result<OwnedFd> {
    let socket = rustix::net::socket_with(
        AddressFamily::UNIX,
        SocketType::STREAM,
        SocketFlags::CLOEXEC | SocketFlags::NONBLOCK,
        None,
    )?;
    rustix::net::connect(&socket, address)?;
    Ok(socket)
}

fn of_account(server: &UCred, own: Uid, number: u32, places: &Places) -> bool {
    if server.uid == own {
        return !marked(&places.processes, server.pid);
    }
    server.uid.is_root()
        && (!places.sessions.is_dir()
            || logged_in(&places.sessions, own, number)
            || std::fs::read_to_string(
                places
                    .processes
                    .join(server.pid.as_raw_pid().to_string())
                    .join("cgroup"),
            )
            .is_ok_and(|cgroup| in_login_session(&cgroup, own)))
}

fn marked(processes: &Path, server: Pid) -> bool {
    std::fs::read(
        processes
            .join(server.as_raw_pid().to_string())
            .join("environ"),
    )
    .is_ok_and(|environment| {
        environment.split(|byte| *byte == 0).any(|entry| {
            entry
                .strip_prefix(VIRTUAL_SCREEN.as_bytes())
                .is_some_and(|value| value.starts_with(b"="))
        })
    })
}

fn in_login_session(cgroup: &str, own: Uid) -> bool {
    let slice = format!("user-{}.slice", own.as_raw());
    cgroup.lines().any(|group| {
        let path = group.splitn(3, ':').nth(2).unwrap_or_default();
        let mut parts = path.split('/').skip_while(|part| *part != slice).skip(1);
        parts
            .next()
            .and_then(|part| part.strip_prefix("session-")?.strip_suffix(".scope"))
            .is_some()
    })
}

fn logged_in(sessions: &Path, own: Uid, number: u32) -> bool {
    std::fs::read_dir(sessions).is_ok_and(|listed| {
        listed.flatten().any(|session| {
            let Ok(state) = std::fs::read_to_string(session.path()) else {
                return false;
            };
            let field = |name: &str| {
                state
                    .lines()
                    .find_map(|line| line.strip_prefix(name)?.strip_prefix('='))
            };
            field("UID").and_then(|uid| uid.parse().ok()) == Some(own.as_raw())
                && field("STATE") != Some("closing")
                && field("DISPLAY").and_then(local_display) == Some(number)
        })
    })
}

fn variables_of(environment: &[u8]) -> BTreeMap<&'static str, OsString> {
    environment
        .split(|byte| *byte == 0)
        .filter_map(|entry| {
            let equals = entry.iter().position(|byte| *byte == b'=')?;
            let (name, value) = entry.split_at(equals);
            let name = VARIABLES
                .into_iter()
                .find(|variable| variable.as_bytes() == name)?;
            Some((name, OsString::from_vec(value[1..].to_vec())))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use rustix::{
        net::UCred,
        process::{Gid, Pid, Uid},
    };

    use super::{Places, VIRTUAL_SCREEN, of_account};

    fn places(folder: &Path) -> Places {
        let places = Places {
            sockets: folder.join("sockets"),
            sessions: folder.join("sessions"),
            processes: folder.join("processes"),
        };
        for made in [&places.sockets, &places.sessions, &places.processes] {
            std::fs::create_dir(made).unwrap();
        }
        places
    }

    fn process(places: &Places, pid: i32, file: &str, contents: &str) -> Pid {
        let folder = places.processes.join(pid.to_string());
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join(file), contents).unwrap();
        Pid::from_raw(pid).unwrap()
    }

    #[test]
    fn only_an_x_server_of_the_account_shows_its_display() {
        let folder = tempfile::tempdir().unwrap();
        let places = places(folder.path());
        let (own, stranger) = (Uid::from_raw(4242), Uid::from_raw(4343));
        let server = |uid, pid| UCred {
            pid,
            uid,
            gid: Gid::ROOT,
        };
        let plain = process(&places, 10, "environ", "HOME=/home/someone\0");
        assert!(of_account(&server(own, plain), own, 0, &places));
        assert!(
            !of_account(&server(stranger, plain), own, 0, &places),
            "another account's server, which may let anyone in"
        );
        let marked = process(&places, 11, "environ", &format!("{VIRTUAL_SCREEN}=1\0"));
        assert!(
            !of_account(&server(own, marked), own, 100, &places),
            "a virtual screen of Kodosi's, whose display its desktop hands on to the account's services"
        );

        let manager = process(
            &places,
            12,
            "cgroup",
            "0::/system.slice/display-manager.service\n",
        );
        let root = server(Uid::ROOT, manager);
        std::fs::write(
            places.sessions.join("3"),
            "UID=4343\nUSER=stranger\nSTATE=active\nDISPLAY=:0\n",
        )
        .unwrap();
        assert!(
            !of_account(&root, own, 0, &places),
            "root's server for another account's sign-in"
        );
        std::fs::write(
            places.sessions.join("4"),
            "UID=4242\nUSER=someone\nSTATE=active\nDISPLAY=:0\n",
        )
        .unwrap();
        assert!(
            of_account(&root, own, 0, &places),
            "root's server for the account, as display managers run it"
        );
        assert!(!of_account(&root, own, 1, &places));

        let started = process(
            &places,
            13,
            "cgroup",
            "1:name=systemd:/user.slice/user-4242.slice/session-2.scope\n0::/user.slice/user-4242.slice/session-2.scope\n",
        );
        assert!(
            of_account(&server(Uid::ROOT, started), own, 1, &places),
            "root's server that startx started in a login session of the account"
        );
        assert!(
            !of_account(&server(Uid::ROOT, started), stranger, 1, &places),
            "root's server that another account's startx started"
        );
        let service = process(
            &places,
            14,
            "cgroup",
            "0::/user.slice/user-4242.slice/user@4242.service/app.slice/x.service\n",
        );
        assert!(
            !of_account(&server(Uid::ROOT, service), own, 1, &places),
            "root's server outside a login session"
        );
    }
}
