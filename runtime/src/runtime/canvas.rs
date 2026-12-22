//! The canvas of a session, and the browser and screen settings of this computer.

use std::path::PathBuf;

#[cfg(feature = "host")]
use serde_json::{Value, json};
#[cfg(feature = "host")]
use uuid::Uuid;

use super::{Runtime, completion::Completion};
use crate::{Command, Error, Result, protocol::parse_id};

impl Runtime {
    #[cfg(feature = "host")]
    pub(super) fn sync_canvas(&mut self, id: &str) {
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
}

impl Runtime {
    pub(super) fn ask_canvas(&mut self, command: &Command) -> Result<()> {
        let id = match command {
            Command::CanvasAsk { session_id, .. } | Command::CanvasAttach { session_id, .. } => {
                parse_id(session_id)?
            }
            _ => return Err(Error::Invalid("expected a canvas request".to_owned())),
        };
        self.reachable(id)?;
        let interrupting = matches!(
            command,
            Command::CanvasAsk {
                request: crate::canvas::CanvasRequest::Desktop {
                    intent: crate::desktop::DesktopIntent::Stop { .. }
                        | crate::desktop::DesktopIntent::LiveStart { .. }
                        | crate::desktop::DesktopIntent::Resume { .. },
                },
                ..
            }
        );
        self.canvas_capacity(interrupting)?;
        let target = self.canvas_target(id)?;
        let answer = match command {
            Command::CanvasAttach { path, page, .. } => {
                let attached = target.attach(PathBuf::from(path), *page);
                Box::pin(async move {
                    attached
                        .await
                        .map(|key| crate::canvas::CanvasAnswer::Attached { key })
                })
            }
            Command::CanvasAsk { request, .. } => target.canvas(request.clone()),
            _ => return Err(Error::Invalid("expected a canvas request".to_owned())),
        };
        let command = command.clone();
        self.spawn(async move {
            Completion::Canvas {
                command,
                result: answer.await,
            }
        });
        Ok(())
    }

    fn canvas_capacity(&self, interrupting: bool) -> Result<()> {
        if interrupting && self.jobs.len() < super::MAX_JOBS + 4 {
            Ok(())
        } else {
            self.job_capacity()
        }
    }

    #[cfg(feature = "host")]
    pub(super) fn use_browser_settings(&mut self, command: &Command) -> Result<()> {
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
                _ => browsers.status().await.map(|status| {
                    let sources: Vec<Value> = status
                        .sources
                        .iter()
                        .map(|source| {
                            json!({
                                "name": source.name,
                                "browser": source.browser,
                                "protected": source.protected,
                            })
                        })
                        .collect();
                    json!({
                        "sources": sources,
                        "sites": status.sites,
                        "engine": status.engine,
                        "getting": status.getting,
                        "formPredictions": status.privacy.form_predictions,
                        "crossSiteCookies": status.privacy.cross_site_cookies,
                        "adblock": status.privacy.adblock,
                        "excludedHosts": status.privacy.excluded_hosts,
                    })
                }),
            };
            Completion::Settings { command, result }
        });
        Ok(())
    }

    #[cfg(feature = "host")]
    pub(super) fn use_screen(&mut self, command: &Command) -> Result<()> {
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
                Ok::<_, crate::text::Text>(json!({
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

    #[cfg(feature = "host")]
    pub(super) fn use_canvas(&mut self, command: &Command) -> Result<()> {
        if matches!(command, Command::CanvasDesktop { .. }) {
            self.postpone_restart();
        }
        let id = parse_id(command.session_id().unwrap_or_default())?;
        let dosi = self
            .dosi_canvas
            .as_ref()
            .filter(|canvas| canvas.id == id)
            .map(|canvas| {
                let name = canvas.entry.name.clone();
                (canvas.place.canvas.clone(), name.clone(), Some(name))
            });
        let (canvas, session, agent) = dosi
            .or_else(|| {
                self.local.get(&id).map(|local| {
                    let agent = local
                        .entry
                        .program
                        .as_deref()
                        .and_then(crate::agents::Agent::named)
                        .map(|agent| agent.label().to_owned());
                    (
                        local.terminal.canvas.clone(),
                        local.entry.name.clone(),
                        agent,
                    )
                })
            })
            .ok_or_else(|| {
                Error::Invalid("Use the canvas of a session on this computer.".to_owned())
            })?;
        let chat = self.local.get(&id).map(|local| local.terminal.chat.clone());
        let desktop_caller = if let Command::CanvasDesktop {
            expected_runtime_incarnation_id,
            caller,
            ..
        } = command
        {
            let incarnation = parse_id(expected_runtime_incarnation_id)?;
            let root = self
                .local
                .get(&id)
                .filter(|local| local.comes_back() && local.terminal.incarnation_id == incarnation)
                .and_then(|local| local.terminal.process)
                .or_else(|| {
                    self.dosi_canvas
                        .as_ref()
                        .filter(|c| c.id == id && c.place.incarnation_id == incarnation)
                        .and_then(|_| self.dosi.desktop_process())
                });
            root.zip(*caller)
        } else {
            None
        };
        self.canvas_capacity(matches!(
            command,
            Command::CanvasDesktop {
                tool: crate::desktop::DesktopTool::Release {},
                ..
            }
        ))?;
        let command = command.clone();
        self.spawn(async move {
            let result = match &command {
                Command::CanvasDesktop { request_id, tool, .. } => {
                    if let Some((root, caller)) = desktop_caller && caller.descends_from(root) {
                        Ok(canvas.desktop.tool(root, request_id, tool.clone()).await)
                    } else {
                        Ok(crate::canvas::CanvasAnswer::DesktopTool {
                            result: crate::desktop::DesktopReply::Failed {
                                code: "refused".into(),
                                message: Some("Run this command in the current Kodosi session, not from another terminal.".into()),
                            },
                        })
                    }
                }
                Command::CanvasShow {
                    paths,
                    address,
                    browser,
                    screen,
                    folder,
                    ..
                } => {
                    let link = match &chat {
                        Some(chat) if !paths.is_empty() => chat.canvas_link().await,
                        _ => None,
                    };
                    let shown = canvas
                        .show(crate::canvas::Show {
                            paths: paths.iter().map(PathBuf::from).collect(),
                            address: address.clone(),
                            browser_as_it_is: *browser,
                            screen: screen.clone(),
                            folder: PathBuf::from(folder),
                            session,
                            agent,
                        })
                        .await;
                    match shown {
                        Ok(shown) => {
                            if let (Some(chat), Some(link)) = (chat, link) {
                                chat.canvas_files(link, shown.files).await;
                            }
                            Ok(shown.answer)
                        }
                        Err(error) => Err(error),
                    }
                }
                Command::CanvasBrowse {
                    folder, arguments, ..
                } => {
                    canvas
                        .browse(PathBuf::from(folder), arguments.clone(), session, agent)
                        .await
                }
                Command::CanvasDocument {
                    folder, arguments, ..
                } => Ok(canvas
                    .document_command(agent, session, PathBuf::from(folder), arguments.clone())
                    .await),
                _ => Err(crate::text::Text::plain("expected a canvas command")),
            };
            Completion::Canvas { command, result }
        });
        Ok(())
    }
}
