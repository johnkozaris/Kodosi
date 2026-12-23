//! The canvases of this computer, and its browser and screen settings.

use std::path::PathBuf;

use kodosi_os::process::Identity;
use uuid::Uuid;

use super::super::Runtime;
use crate::{
    Command, Error, Result,
    agents::Agent,
    canvas::{CanvasAnswer, CanvasHandle, Show},
    desktop::{DesktopCode, DesktopReply, DesktopTool},
    protocol::{Reply, SharedScreen, parse_id},
    text::Text,
};

impl Runtime {
    /// The canvas of a session on this computer, with the names of the session and its agent.
    fn own_canvas(&self, id: Uuid) -> Result<(CanvasHandle, String, Option<String>)> {
        if let Some(dosi) = self
            .here
            .dosi_canvas
            .as_ref()
            .filter(|canvas| canvas.id == id)
        {
            let name = dosi.entry.name.clone();
            return Ok((dosi.place.canvas.clone(), name.clone(), Some(name)));
        }
        let local = self.here.local.get(&id).ok_or_else(|| {
            Error::Invalid("Use the canvas of a session on this computer.".to_owned())
        })?;
        let agent = local.entry.program.as_deref().and_then(Agent::named);
        Ok((
            local.terminal.canvas.clone(),
            local.entry.name.clone(),
            agent.map(|agent| agent.label().to_owned()),
        ))
    }

    pub(in crate::runtime) fn use_canvas(&mut self, command: &Command) -> Result<()> {
        let id = parse_id(command.session_id().unwrap_or_default())?;
        let (canvas, session, agent) = self.own_canvas(id)?;
        self.canvas_capacity(false)?;
        match command {
            Command::CanvasShow {
                paths,
                address,
                browser,
                screen,
                folder,
                ..
            } => {
                let chat = self
                    .here
                    .local
                    .get(&id)
                    .map(|local| local.terminal.chat.clone());
                let show = Show {
                    paths: paths.iter().map(PathBuf::from).collect(),
                    address: address.clone(),
                    browser_as_it_is: *browser,
                    screen: screen.clone(),
                    folder: PathBuf::from(folder),
                    session,
                    agent,
                };
                self.canvas_job(command, async move {
                    let link = match &chat {
                        Some(chat) if !show.paths.is_empty() => chat.canvas_link().await,
                        _ => None,
                    };
                    let shown = canvas.show(show).await?;
                    if let (Some(chat), Some(link)) = (chat, link) {
                        chat.canvas_files(link, shown.files).await;
                    }
                    Ok(shown.answer)
                });
            }
            Command::CanvasBrowse {
                folder, arguments, ..
            } => {
                let (folder, arguments) = (PathBuf::from(folder), arguments.clone());
                self.canvas_job(command, async move {
                    Ok(canvas.browse(folder, &arguments, &session, agent).await?)
                });
            }
            Command::CanvasDocument {
                folder, arguments, ..
            } => {
                let (folder, arguments) = (PathBuf::from(folder), arguments.clone());
                self.canvas_job(command, async move {
                    Ok(canvas
                        .document_command(agent, session, folder, arguments)
                        .await)
                });
            }
            _ => return Err(Error::Invalid("expected a canvas command".to_owned())),
        }
        Ok(())
    }

    /// Lets an agent use the apps of this computer, when its own session asks.
    pub(in crate::runtime) fn use_desktop(
        &mut self,
        command: &Command,
        session: &str,
        incarnation: &str,
        caller: Option<Identity>,
        tool: &DesktopTool,
    ) -> Result<()> {
        self.postpone_restart();
        let id = parse_id(session)?;
        let (canvas, ..) = self.own_canvas(id)?;
        let incarnation = parse_id(incarnation)?;
        let root = self
            .here
            .local
            .get(&id)
            .filter(|local| local.comes_back() && local.terminal.incarnation_id == incarnation)
            .and_then(|local| local.terminal.process)
            .or_else(|| {
                self.here
                    .dosi_canvas
                    .as_ref()
                    .filter(|canvas| canvas.id == id && canvas.place.incarnation_id == incarnation)
                    .and_then(|_| self.dosi.desktop_process())
            });
        self.canvas_capacity(matches!(tool, DesktopTool::Release {}))?;
        let (request, tool) = (command.request_id().to_owned(), tool.clone());
        self.canvas_job(command, async move {
            match root.zip(caller) {
                Some((root, caller)) if caller.descends_from(root) => {
                    Ok(canvas.desktop.tool(root, &request, tool).await)
                }
                _ => Ok(CanvasAnswer::DesktopTool {
                    result: DesktopReply::Failed {
                        code: DesktopCode::Refused,
                        message: Some("Run this command in the current Kodosi session, not from another terminal.".into()),
                    },
                }),
            }
        });
        Ok(())
    }

    pub(in crate::runtime) fn use_browser_settings(&mut self, command: &Command) -> Result<()> {
        self.job_capacity()?;
        let browsers = self.here.services.browsers.clone();
        let asked = command.clone();
        self.change_settings(command, async move {
            Ok(match &asked {
                Command::BrowserCopy { name, scope, .. } => Some(Reply::SignInsCopied {
                    sites: browsers.copy_sign_ins(name, scope).await? as u64,
                }),
                Command::BrowserForget { .. } => Some(Reply::SignInsForgotten {
                    sites: browsers.forget_sign_ins().await? as u64,
                }),
                Command::BrowserClear { .. } => {
                    browsers.clear().await?;
                    None
                }
                Command::BrowserGet { .. } => {
                    browsers.get().await?;
                    None
                }
                Command::BrowserSet {
                    form_predictions,
                    cross_site_cookies,
                    adblock,
                    excluded_hosts,
                    ..
                } => {
                    let privacy = shared_browser::Privacy {
                        form_predictions: *form_predictions,
                        cross_site_cookies: *cross_site_cookies,
                        adblock: *adblock,
                        excluded_hosts: excluded_hosts.clone(),
                    };
                    browsers.use_privacy(privacy).await;
                    None
                }
                _ => Some(browsers.status().await?),
            })
        });
        Ok(())
    }

    /// The settings of a computer stay changed when the person leaves meanwhile.
    fn change_settings(
        &mut self,
        command: &Command,
        change: impl Future<Output = std::result::Result<Option<Reply>, Text>> + Send + 'static,
    ) {
        let command = command.clone();
        self.spawn(change, move |runtime, result, _| match result {
            Ok(Some(reply)) => runtime.reply(&command, reply),
            Ok(None) => runtime.result(&command),
            Err(message) => runtime.error(&command, &Error::Text(message)),
        });
    }

    pub(in crate::runtime) fn use_screen(&mut self, command: &Command) -> Result<()> {
        let screen = self.here.services.screen.clone();
        let allow = match command {
            Command::ScreenAllow { allowed, .. } => Some(*allowed),
            _ => None,
        };
        if allow == Some(false) {
            self.here.services.desktop.revoke();
            screen.turn_off();
        }
        self.job_capacity()?;
        self.change_settings(command, async move {
            if allow == Some(true) {
                screen.turn_on().await?;
            }
            let access = screen.access().await;
            let screen = SharedScreen {
                allowed: screen.is_allowed(),
                available: screen.shares_a_display().await,
                access,
            };
            Ok(Some(match allow {
                Some(_) => Reply::ScreenAllowed { screen },
                None => Reply::Screen { screen },
            }))
        });
        Ok(())
    }
}
