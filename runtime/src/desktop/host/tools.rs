//! What an agent asks for: to find a window, use it, wait for it and let it go.

use std::{mem::DropGuard, time::Duration};

use ::desktop::Operation;
use tokio::time::timeout;
use uuid::Uuid;

use super::{
    Caller, Session, lock,
    operate::{READ, Writer},
    route::Route,
    run::{Grant, WindowRun},
    targets::select,
    viewer::Viewer,
};
use crate::{
    desktop::{
        DesktopCode as Code, DesktopComputer, DesktopPhase as Phase, DesktopReply as Reply,
        DesktopTool as Tool,
    },
    protocol::check::Checked as _,
};

const RESUME: Duration = Duration::from_secs(45);

/// The window that the agent uses now, and the way to it when it is on another computer.
struct Used {
    grant: Grant,
    route: Option<Route>,
}

/// One request of an agent.
struct Ask<'a> {
    program: Caller,
    request: &'a str,
    used: Option<Used>,
}

impl Ask<'_> {
    fn route(&self) -> Option<&Route> {
        self.used.as_ref()?.route.as_ref()
    }
}

impl Session {
    pub(super) async fn use_tool(
        &self,
        program: Caller,
        request: &str,
        tool: Tool,
    ) -> Result<Reply, Code> {
        if !self.private(program) || !tool.is_valid() {
            return Err(Code::Refused);
        }
        let ask = Ask {
            program,
            request,
            used: self.used(program, &tool)?,
        };
        match tool {
            Tool::Spaces {} if program == Caller::Peer => Err(Code::Refused),
            Tool::Spaces {} => Ok(Reply::Spaces {
                computer: ask.route().map(|route| route.computer.clone()),
                computers: lock(&self.host.0.computers).clone(),
            }),
            Tool::Windows { computer, find } => self.windows(&ask, computer, find).await,
            Tool::Focus {
                computer,
                window,
                find,
            } => self.focus(&ask, computer, window, find).await,
            Tool::Release {} => {
                self.release(&ask).await?;
                Ok(Reply::Status {
                    state: Code::Released,
                    result: None,
                })
            }
            _ if let Some(route) = ask.route() => route.tool(request, tool).await,
            Tool::Status {} => {
                let state = self.state(&Viewer::Local);
                if !matches!(state.phase, Phase::Idle | Phase::Agent) {
                    return Err(Code::Paused);
                }
                Ok(Reply::Status {
                    state: state.run.map_or(Code::Idle, |_| Code::Active),
                    result: state.result,
                })
            }
            Tool::WaitResume {} => {
                let run = self.run_of(&ask)?;
                timeout(RESUME, self.resumed(run))
                    .await
                    .map_err(|_| Code::Paused)??;
                self.operate(&ask, READ).await
            }
            Tool::Use { action } => self.operate(&ask, action).await,
        }
    }

    fn used(&self, program: Caller, tool: &Tool) -> Result<Option<Used>, Code> {
        let held = lock(&self.host.0.run);
        let Some(run) = held.as_ref() else {
            return Ok(None);
        };
        let waits = matches!(tool, Tool::WaitResume {} | Tool::Status {});
        if !self.uses(run) || run.program != program {
            return Err(Code::Busy);
        }
        if run.state.phase != Phase::Agent && !waits {
            return Err(Code::Paused);
        }
        if run.inflight && matches!(tool, Tool::Focus { .. }) {
            return Err(Code::Busy);
        }
        Ok(Some(Used {
            grant: run.grant(),
            route: run.route.clone(),
        }))
    }

    fn run_of<'a>(&self, ask: &'a Ask<'_>) -> Result<&'a str, Code> {
        match &ask.used {
            Some(used) => Ok(&used.grant.run),
            None if *lock(&self.channel.ended) == Some(Code::Stopped) => Err(Code::Stopped),
            None => Err(Code::NoWindow),
        }
    }

    async fn operate(&self, ask: &Ask<'_>, op: Operation) -> Result<Reply, Code> {
        let run = self.run_of(ask)?;
        self.execute(Writer::Agent(ask.program), ask.request, run, op)
            .await
    }

    async fn resumed(&self, run: &str) -> Result<(), Code> {
        let mut changes = self.subscribe();
        loop {
            changes.borrow_and_update();
            let state = self.state(&Viewer::Local);
            if state.run.as_deref() != Some(run) || state.phase == Phase::Stopping {
                return Err(Code::Stopped);
            }
            if state.phase == Phase::Agent {
                return Ok(());
            }
            changes.changed().await.map_err(|_| Code::Stopped)?;
        }
    }

    /// The computer that the agent names, else the one that it uses already.
    fn place(
        &self,
        ask: &Ask<'_>,
        device: Option<String>,
    ) -> Result<Option<DesktopComputer>, Code> {
        let used = ask.route().map(|route| route.computer.device.as_str());
        self.destination(device.as_deref().or(used))
    }

    async fn windows(
        &self,
        ask: &Ask<'_>,
        computer: Option<String>,
        find: Option<String>,
    ) -> Result<Reply, Code> {
        if let Some(there) = self.place(ask, computer)? {
            let known = ask
                .route()
                .filter(|route| route.computer.device == there.device);
            let route = match known {
                Some(route) => route.clone(),
                None => Route::open(self, there.clone(), Uuid::now_v7()).await?,
            };
            let tool = Tool::Windows {
                computer: None,
                find,
            };
            let mut reply = route.tool(ask.request, tool).await?;
            if let Reply::Windows { computer, .. } = &mut reply {
                *computer = Some(there);
            }
            return Ok(reply);
        }
        let (_, entries) = self.catalog().await?;
        if !self.private(ask.program) {
            return Err(Code::Refused);
        }
        let query = find.unwrap_or_default().trim().to_lowercase();
        let windows = entries.into_iter().map(|entry| entry.window);
        Ok(Reply::Windows {
            computer: None,
            windows: windows.filter(|w| w.matches(&query)).take(128).collect(),
        })
    }

    async fn focus(
        &self,
        ask: &Ask<'_>,
        computer: Option<String>,
        window: String,
        find: Option<String>,
    ) -> Result<Reply, Code> {
        let there = self.place(ask, computer)?;
        let origin = self.channel.origin.as_ref();
        let id = origin.map_or_else(Uuid::now_v7, |origin| origin.run);
        let mut run = WindowRun::new(&self.channel, ask.program, id);
        if let Some(there) = there {
            let focus = Tool::Focus {
                computer: None,
                window,
                find,
            };
            if let Some(route) = ask.route()
                && route.computer.device == there.device
            {
                let reply = route.tool(ask.request, focus.clone()).await?;
                let switches = |reply: &Reply| {
                    matches!(
                        reply,
                        Reply::Status {
                            state: Code::Switch,
                            ..
                        }
                    )
                };
                if !switches(&reply) {
                    return Ok(reply);
                }
            }
            run.state.computer = Some(there.clone());
            let route = Route::open(self, there, id).await?;
            run.route = Some(route.clone());
            self.release(ask).await?;
            let grant = self.install(run)?;
            let abandoned = self.guard(&grant, Code::TargetGone);
            let reply = route.tool(ask.request, focus).await?;
            if matches!(reply, Reply::Observed { .. }) {
                DropGuard::dismiss(abandoned);
            }
            return Ok(reply);
        }

        let (listing, mut entries) = self.catalog().await?;
        let index = select(entries.iter().map(|entry| &entry.window), &window)?;
        let entry = entries.swap_remove(index);
        let read = Operation::Inspect { find, image: false };
        if let Some(used) = &ask.used {
            let same = |held: &WindowRun| {
                held.id == used.grant.run && held.target.as_ref().is_some_and(|t| entry.is(t))
            };
            if self.held(same, |_| ()).is_some() {
                return self.operate(ask, read).await;
            }
            if ask.program == Caller::Peer {
                // The run belongs to the other computer, so that one ends it and starts again.
                return Ok(Reply::Status {
                    state: Code::Switch,
                    result: None,
                });
            }
        }
        self.bind(&mut run, &listing, &entry);
        self.release(ask).await?;
        let grant = self.enter(run, None).await?;
        let abandoned = self.guard(&grant, Code::TargetGone);
        let writer = Writer::Agent(ask.program);
        let reply = self.execute(writer, ask.request, &grant.run, read).await?;
        DropGuard::dismiss(abandoned);
        Ok(reply)
    }

    async fn release(&self, ask: &Ask<'_>) -> Result<(), Code> {
        let Some(used) = &ask.used else {
            return Ok(());
        };
        let stopped = match &used.route {
            Some(route) => match route.tool(ask.request, Tool::Release {}).await? {
                Reply::Status {
                    state: Code::Released,
                    ..
                } => self.stop(|held| held.id == used.grant.run, Code::Released),
                Reply::Failed {
                    code: Code::Paused, ..
                } => return Err(Code::Paused),
                _ => return Err(Code::OutcomeUnknown),
            },
            None => {
                let released = self.during(&used.grant, |run| run.end(Code::Released));
                Some(released.ok_or(Code::Paused)?)
            }
        };
        if let Some(stopped) = stopped {
            stopped.cancelled().await;
        }
        if *lock(&self.channel.ended) == Some(Code::Released) {
            Ok(())
        } else {
            Err(Code::OutcomeUnknown)
        }
    }
}
