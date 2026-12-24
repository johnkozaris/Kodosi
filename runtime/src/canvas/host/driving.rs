//! What an agent does in the browser of a canvas, one command after the other.

use std::{path::PathBuf, sync::Arc, time::Duration};

use serde_json::json;
use shared_browser::{Dialog, WindowEnd};
use uuid::Uuid;

use super::{
    browser::{Browser, Marked, Opened, closed, stopped},
    browser_agent::{History, Run, blocked},
    browser_command::{BrowserCommand, refused_error},
    handle::CanvasHandle,
    measure::Page,
};
use crate::{
    canvas::{BrowserAction, BrowserDoing, CanvasAnswer},
    text::Text,
};

const COMMAND_LIMIT: Duration = Duration::from_mins(2);
/// People see the pointer of the agent arrive before the page answers.
const POINTER_LEAD: Duration = Duration::from_millis(280);

struct Turn<'a> {
    canvas: &'a CanvasHandle,
    browser: Uuid,
    page: Page,
    command: BrowserCommand<'a>,
    agent: String,
}

impl CanvasHandle {
    pub(crate) async fn browse(
        &self,
        folder: PathBuf,
        arguments: &[String],
        session: &str,
        agent: Option<String>,
    ) -> Result<CanvasAnswer, Text> {
        self.drive(true, folder, arguments, session, agent).await
    }

    pub(super) async fn drive(
        &self,
        shown: bool,
        folder: PathBuf,
        arguments: &[String],
        session: &str,
        agent: Option<String>,
    ) -> Result<CanvasAnswer, Text> {
        let command = BrowserCommand::parse(arguments);
        if let Some(refused) = command.refused() {
            return Err(refused_error(refused));
        }
        let shown = shown && command.name != "highlight";
        let (browser, turns) = self
            .ask(move |canvas| Box::pin(std::future::ready(canvas.use_browser(shown))))
            .await?;
        let mut history = turns.lock().await;
        let opened = self.window(Some(browser), true).await?;
        let Opened {
            window,
            closed: off,
        } = opened;
        let turn = Turn {
            canvas: self,
            browser,
            page: Page {
                agent: Arc::clone(&self.agent),
                window: window.clone(),
                folder,
            },
            command,
            agent: agent.unwrap_or_else(|| "The agent".to_owned()),
        };
        tokio::select! {
            biased;
            () = off.cancelled() => Err(closed()),
            end = window.closed() => Err(match end {
                WindowEnd::LastTab => closed(),
                _ => stopped(),
            }),
            answer = turn.run(&mut history, session) => answer,
        }
    }
}

impl Turn<'_> {
    async fn run(&self, history: &mut History, session: &str) -> Result<CanvasAnswer, Text> {
        let (window, command) = (&self.page.window, &self.command);
        let used = history.since_use(window.used_at());
        let dialog = window.state().borrow().dialog.clone();
        if let Some(dialog) = dialog.as_ref().filter(|_| command.needs_page()) {
            return Ok(blocked(dialog, command.name, used.is_some()));
        }
        history.begin();
        window.driven(command.acting()).await;
        if command.name != "highlight" {
            let run = self.act(dialog).await?;
            return Ok(history.format_answer(run, session, used));
        }
        let (json, marked) = (command.json(), self.highlight().await?);
        let code = i32::from(marked.is_err());
        let text = match marked {
            Ok(place) if json => json!({"success": true, "data": place}).to_string(),
            Err(message) if json => json!({"success": false, "error": message}).to_string(),
            Err(message) => message,
            Ok(place) => format!(
                "Highlighted {} on the browser of {session}.",
                place["target"].as_str().unwrap_or_default()
            ),
        };
        if json {
            return Ok(CanvasAnswer::Text { text, code });
        }
        let run = Run { code, output: text };
        Ok(history.format_answer(run, session, used))
    }

    async fn act(&self, dialog: Option<Dialog>) -> Result<Run, Text> {
        let (window, command) = (&self.page.window, &self.command);
        let acting = command.acting();
        if let Some((kind, target)) = command.doing {
            let point = match target.filter(|_| window.is_watched()) {
                Some(target) => self.page.point(target).await,
                None => None,
            };
            let doing = BrowserDoing {
                agent: self.agent.clone(),
                kind,
                point,
            };
            self.change(move |browser| {
                if acting {
                    browser.clear_highlight();
                }
                browser.listed.doing = Some(doing);
            })
            .await;
            if point.is_some() {
                tokio::time::sleep(POINTER_LEAD).await;
            }
        }
        let alone = command.name == "dialog" && !window.driver().is_attached();
        let run = match dialog.filter(|_| alone) {
            Some(dialog) => Ok(command.answer(window, dialog).await),
            None => self.page.run(command.arguments, COMMAND_LIMIT).await,
        };
        let action = acting.then(|| self.action());
        let browser = self.browser;
        self.canvas
            .step(move |canvas| canvas.agent_did(browser, action))
            .await;
        self.noticed(run).await
    }

    /// Marks an element. Gives where it is, or why nothing is marked.
    async fn highlight(&self) -> Result<Result<serde_json::Value, String>, Text> {
        let Some(target) = self.command.operand else {
            return Ok(Err("Missing element to highlight.".to_owned()));
        };
        let measured = self.page.mark(target).await;
        let (area, page) = match self.noticed(measured).await? {
            Ok(found) => found,
            Err(message) => return Ok(Err(message)),
        };
        let marked = Marked {
            folder: self.page.folder.clone(),
            target: target.to_owned(),
            page,
            measuring: None,
        };
        let (browser, action) = (self.browser, self.action());
        self.canvas
            .step(move |canvas| canvas.highlight(browser, marked, area, action))
            .await;
        let (x, y, width, height) = area;
        Ok(Ok(json!({
            "target": target, "x": x, "y": y, "width": width, "height": height
        })))
    }

    fn action(&self) -> BrowserAction {
        BrowserAction {
            agent: self.agent.clone(),
            words: self.command.words(),
        }
    }

    async fn change(&self, change: impl FnOnce(&mut Browser) + Send + 'static) {
        let browser = self.browser;
        self.canvas
            .step(move |canvas| canvas.change_browser(browser, change))
            .await;
    }

    /// Shows a problem on the canvas too.
    async fn noticed<T>(&self, result: Result<T, Text>) -> Result<T, Text> {
        if let Err(problem) = &result {
            let problem = problem.clone();
            self.change(move |browser| browser.fail(&problem)).await;
        }
        result
    }
}
