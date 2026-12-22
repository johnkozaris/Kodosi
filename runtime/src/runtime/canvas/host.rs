//! The canvases of this computer, and its browser and screen settings.

use std::path::PathBuf;

use kodosi_os::process::Identity;
use serde_json::json;
use uuid::Uuid;

use super::super::{Runtime, completion::Completion};
use crate::{
    Command, Error, Result,
    agents::Agent,
    canvas::{CanvasAnswer, CanvasHandle, Show},
    desktop::{DesktopReply, DesktopTool},
    protocol::parse_id,
    text::Text,
};

impl Runtime {
    pub(in crate::runtime) fn sync_canvas(&mut self, id: &str) {
        let Ok(id) = Uuid::parse_str(id) else {
            return;
        };
        if self.sync_dosi_canvas(id) {
            return;
        }
        let Some(local) = self.local.get_mut(&id) else {
            return;
        };
        let canvas = local.terminal.canvas.current();
        if local.entry.canvas != canvas {
            local.entry.canvas = canvas;
            self.publish_catalog();
        }
    }

    /// The canvas of a session on this computer, with the names of the session and its agent.
    fn own_canvas(&self, id: Uuid) -> Result<(CanvasHandle, String, Option<String>)> {
        if let Some(dosi) = self.dosi_canvas.as_ref().filter(|canvas| canvas.id == id) {
            let name = dosi.entry.name.clone();
            return Ok((dosi.place.canvas.clone(), name.clone(), Some(name)));
        }
        let local = self.local.get(&id).ok_or_else(|| {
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
                let chat = self.local.get(&id).map(|local| local.terminal.chat.clone());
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
                    canvas.browse(folder, arguments, session, agent).await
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
            .local
            .get(&id)
            .filter(|local| local.comes_back() && local.terminal.incarnation_id == incarnation)
            .and_then(|local| local.terminal.process)
            .or_else(|| {
                self.dosi_canvas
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
                        code: "refused".into(),
                        message: Some("Run this command in the current Kodosi session, not from another terminal.".into()),
                    },
                }),
            }
        });
        Ok(())
    }

    pub(in crate::runtime) fn use_browser_settings(&mut self, command: &Command) -> Result<()> {
        self.job_capacity()?;
        let browsers = self.services.browsers.clone();
        let command = command.clone();
        self.spawn(async move {
            let result = match &command {
                Command::BrowserCopy { name, scope, .. } => browsers
                    .copy_sign_ins(name, scope)
                    .await
                    .map(|sites| json!({ "sites": sites })),
                Command::BrowserForget { .. } => browsers
                    .forget_sign_ins()
                    .await
                    .map(|sites| json!({ "sites": sites })),
                Command::BrowserClear { .. } => browsers.clear().await.map(|()| json!({})),
                Command::BrowserGet { .. } => browsers.get().await.map(|()| json!({})),
                Command::BrowserSet {
                    form_predictions,
                    cross_site_cookies,
                    adblock,
                    excluded_hosts,
                    ..
                } => browsers
                    .use_privacy(shared_browser::Privacy {
                        form_predictions: *form_predictions,
                        cross_site_cookies: *cross_site_cookies,
                        adblock: *adblock,
                        excluded_hosts: excluded_hosts.clone(),
                    })
                    .await
                    .map(|()| json!({})),
                _ => browsers.status().await.map(|status| json!(status)),
            };
            Completion::Settings { command, result }
        });
        Ok(())
    }

    pub(in crate::runtime) fn use_screen(&mut self, command: &Command) -> Result<()> {
        let screen = self.services.screen.clone();
        let turn_on = matches!(command, Command::ScreenAllow { allowed: true, .. });
        if matches!(command, Command::ScreenAllow { allowed: false, .. }) {
            self.services.desktop.revoke();
            screen.turn_off();
        }
        self.job_capacity()?;
        let command = command.clone();
        self.spawn(async move {
            let result = async {
                if turn_on {
                    screen.turn_on().await?;
                }
                let access = screen.access().await;
                Ok::<_, Text>(json!({
                    "allowed": *screen.allowed().borrow(),
                    "available": screen.shares_a_display().await,
                    "access": access,
                }))
            }
            .await;
            Completion::Settings { command, result }
        });
        Ok(())
    }
}
