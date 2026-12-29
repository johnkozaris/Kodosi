use std::{
    io::Write,
    sync::Arc,
    time::{Duration, Instant},
};

use cua_driver_contract::{ActionDeliveryMode, ActionEffect, ActionRoute};
use cua_driver_sdk::{
    ConfiguredDriverOptions, CuaDriver, CuaDriverSession, RuntimeAuthorizationOptions,
    SessionPermissionMode::Bounded, ToolResult, TrustedSessionOptions,
};
use desktop::{
    Action, Command, Effect, Failure, Image, MAX_CONTROLS, Observation, Open, Operation, Outcome,
    Window, is_toggle,
};
use serde_json::{Value, json};

#[cfg(target_os = "macos")]
mod activity;
mod capture;
mod controls;

use capture::{Capture, IMAGE_EDGE, Picture};
use controls::{Element, Projection, Surface, checked, matches_value, project, unique};

const VERIFY_FOR: Duration = Duration::from_millis(750);

#[derive(Clone, Copy)]
enum Input {
    Control,
    Menu,
    Pixels,
}

/// How the driver is asked for an action, and what the control has to say afterwards.
struct Request {
    name: &'static str,
    args: Value,
    expected: Option<String>,
}

impl Request {
    fn of(change: Action, element: &Element, expect: Option<String>) -> Result<Self, Failure> {
        let mut args = json!({"element_token": element.token});
        let mut expected = expect;
        let name = match change {
            Action::Click { .. } => "click",
            Action::Set { value } => {
                expected.get_or_insert_with(|| value.clone());
                if is_toggle(&element.control.role) {
                    if checked(&value).is_none()
                        || element.control.value.as_deref().and_then(checked).is_none()
                    {
                        return Err(Failure::Unsupported);
                    }
                    "click"
                } else {
                    args["value"] = json!(value);
                    "set_value"
                }
            }
            Action::Type { text } => {
                args["text"] = json!(text);
                "type_text"
            }
            Action::Press { key } => {
                args["key"] = json!(key);
                "press_key"
            }
            Action::Scroll { direction, amount } => {
                args["direction"] = json!(direction);
                args["amount"] = json!(amount);
                "scroll"
            }
            Action::Point { .. } => return Err(Failure::Refused),
        };
        if !cfg!(target_os = "macos") || name != "set_value" {
            args["delivery_mode"] = json!("background");
        }
        Ok(Self {
            name,
            args,
            expected,
        })
    }
}

fn failure(result: &ToolResult) -> Failure {
    let details: Value = result
        .structured_json
        .as_deref()
        .and_then(|s| serde_json::from_str(s).ok())
        .unwrap_or_default();
    // A failed operation may have sent part of the input. Only a refusal rules that out.
    if details["status"] != "refused" {
        return Failure::OutcomeUnknown;
    }
    match result.error_code.as_deref().unwrap_or_default() {
        "user_busy" => Failure::UserBusy,
        "input_busy" | "app_unresponsive" => Failure::Busy,
        _ if details["reason"] == "windowserver_busy" => Failure::Busy,
        "window_not_found" | "window_pid_mismatch" => Failure::TargetGone,
        "stale_element_token"
        | "stale_revision"
        | "capture_expired"
        | "capture_not_found"
        | "capture_frame_mismatch" => Failure::StaleView,
        "permission_denied" | "security_prompt_protected" | "invalid_arguments" => Failure::Refused,
        _ => Failure::Unsupported,
    }
}

struct View {
    id: String,
    partial: bool,
    image: Option<Image>,
}

pub struct Driver {
    sdk: Arc<CuaDriver>,
    session: Arc<CuaDriverSession>,
    window: Window,
    generation: String,
    directed: bool,
    revision: u64,
    elements: Vec<Element>,
    surface: Option<Surface>,
    last_sent: Option<String>,
    image: Option<Capture>,
    query: Option<String>,
}

impl Driver {
    pub fn open(open: &Open) -> Result<Self, Failure> {
        #[cfg(target_os = "macos")]
        platform_macos::apple_events::refuse_ungranted_automation(true);
        let mut file = tempfile::NamedTempFile::new().map_err(|_| Failure::Refused)?;
        let manifest = json!({
            "version": 3,
            "expires_after": "1h",
            "idle_timeout": "5m",
            "allow": {"tools": ["get_window_state", "click", "set_value", "type_text", "press_key", "scroll", "drag"]},
            "resources": {"desktop": {"windows": [{"pid":open.window.pid, "window_id":open.window.id}]}}
        });
        file.write_all(manifest.to_string().as_bytes())
            .map_err(|_| Failure::Refused)?;
        let path = file.path().to_str().ok_or(Failure::Refused)?.to_owned();
        let sdk = CuaDriver::create_configured(ConfiguredDriverOptions {
            authorization: RuntimeAuthorizationOptions {
                allowed_modes: vec![Bounded],
                compatibility_mode: Bounded,
                compatibility_capability_manifest_path: Some(path.clone()),
                unrestricted_acknowledged: false,
                max_session_ttl_seconds: 3600,
                max_idle_ttl_seconds: 300,
            },
        })
        .map_err(|_| Failure::Unsupported)?;
        let session = sdk
            .create_trusted_session(TrustedSessionOptions {
                public_session: open.generation.clone(),
                mode: Bounded,
                ttl_seconds: 3600,
                idle_ttl_seconds: 300,
                capability_manifest_path: Some(path),
            })
            .map_err(|_| Failure::Refused)?;
        Ok(Self {
            sdk,
            session,
            window: open.window,
            generation: open.generation.clone(),
            directed: open.directed,
            revision: 0,
            elements: Vec::new(),
            surface: None,
            last_sent: None,
            image: None,
            query: None,
        })
    }

    pub async fn close(self) -> bool {
        self.session.close();
        self.sdk.shutdown().await.is_ok()
    }

    async fn call(&self, name: &str, mut args: Value) -> Result<ToolResult, Failure> {
        if cua_driver_core::input_revoked() {
            return Err(Failure::Refused);
        }
        args["pid"] = json!(self.window.pid);
        args["window_id"] = json!(self.window.id);
        let result = self
            .session
            .call_tool(name.to_owned(), args.to_string())
            .await
            .map_err(|_| Failure::OutcomeUnknown)?;
        if result.is_error {
            return Err(failure(&result));
        }
        Ok(result)
    }

    async fn dispatch(&self, name: &str, mut args: Value) -> Result<Effect, Failure> {
        // The scoped read below replaces only the SDK's generic change-report wait.
        // The SDK keeps watching for focus changes and still finishes native delivery.
        if cfg!(target_os = "macos") {
            args["post_action_wait"] = json!("none");
        }
        let result = self.call(name, args).await?;
        let action = result.action().ok_or(Failure::OutcomeUnknown)?;
        let mode = action.delivery.as_ref().map(|delivery| delivery.mode);
        // A dedicated background pointer can also use the system input queue.
        if mode == Some(ActionDeliveryMode::Foreground)
            || (action.route == ActionRoute::GlobalInput
                && mode != Some(ActionDeliveryMode::Background))
        {
            return Err(Failure::OutcomeUnknown);
        }
        // The driver reports end-of-edit separately. We check the requested value in a fresh view.
        match action.effect {
            ActionEffect::Refused => Err(Failure::Refused),
            ActionEffect::Partial | ActionEffect::SuspectedNoop => Ok(Effect::NotObserved),
            ActionEffect::Confirmed | ActionEffect::Unverifiable => Ok(Effect::Sent),
        }
    }

    async fn read(&mut self, find: Option<String>, image: Picture) -> Result<View, Failure> {
        self.revision = self.revision.checked_add(1).ok_or(Failure::StaleView)?;
        self.surface = None;
        self.last_sent = None;
        self.image = None;
        self.query = find;
        self.sample(image)
            .await
            .inspect_err(|_| self.elements.clear())
    }

    async fn check(&mut self, image: bool) -> Result<(), Failure> {
        if self.surface.is_none() {
            return Err(Failure::StaleView);
        }
        let image = if image {
            self.image.as_ref().ok_or(Failure::StaleView)?.recheck()
        } else {
            Picture::None
        };
        if let Err(code) = self.sample(image).await {
            self.surface = None;
            self.image = None;
            if code != Failure::StaleView {
                self.elements.clear();
            }
            for element in &mut self.elements {
                element.token.clear();
                element.control.value = None;
            }
            return Err(match code {
                Failure::TargetGone => code,
                _ => Failure::StaleView,
            });
        }
        Ok(())
    }

    async fn sample(&mut self, picture: Picture) -> Result<View, Failure> {
        let image = !matches!(picture, Picture::None);
        let mut args = json!({
            "include_screenshot":image, "tree_format":"elements", "max_elements":MAX_CONTROLS,
        });
        if image {
            args["max_image_dimension"] = json!(IMAGE_EDGE);
            if let Picture::Crop { id, region } = &picture {
                args["capture_id"] = json!(id);
                args["region"] = json!(region);
            }
        } else if let Some(query) = &self.query {
            args["query"] = json!(query);
        }
        let result = self.call("get_window_state", args).await?;
        let body: Value =
            serde_json::from_str(result.structured_json.as_deref().ok_or(Failure::Refused)?)
                .map_err(|_| Failure::Refused)?;
        if body["pid"].as_u64() != Some(u64::from(self.window.pid))
            || body["window_id"].as_u64() != Some(self.window.id)
        {
            return Err(Failure::TargetGone);
        }
        if body["ax_host_window_id"].is_number()
            || ["owned_windows", "dialogs", "popups"].iter().any(|key| {
                body[*key]
                    .as_array()
                    .is_some_and(|windows| !windows.is_empty())
            })
            || body["degraded_reason"]
                .as_str()
                .is_some_and(|reason| reason.contains("identity_unproven"))
        {
            return Err(Failure::Refused);
        }
        let view = format!("{}-{}", self.generation, self.revision);
        let projection = project(
            &body,
            &view,
            if result.degraded { &[] } else { &self.elements },
        )?;
        if let Some(surface) = &self.surface
            && (result.degraded || !projection.matches(surface, &self.elements))
        {
            let fresh = unique(&projection.elements);
            self.elements.retain(|old| {
                !result.degraded
                    && !projection.surface.truncated
                    && old
                        .identity()
                        .is_some_and(|id| matches!(fresh.get(&id), Some(Some(_))))
            });
            return Err(Failure::StaleView);
        }
        let Projection { elements, surface } = projection;
        let image = if image {
            if surface.protected || result.degraded || !capture::is_complete(&body) {
                return Err(Failure::Refused);
            }
            let (capture, image) = Capture::read(&body, result.images, &view, self.image.as_ref())?;
            if image.region.is_some() != matches!(picture, Picture::Crop { .. }) {
                return Err(Failure::Refused);
            }
            if self
                .image
                .as_ref()
                .is_some_and(|old| !old.matches(&capture))
            {
                return Err(Failure::StaleView);
            }
            self.image = Some(capture);
            Some(image)
        } else {
            None
        };
        self.elements = elements;
        let partial = surface.partial || result.degraded;
        self.surface = (!result.degraded).then_some(surface);
        Ok(View {
            id: view,
            image,
            partial,
        })
    }

    fn observation(&self, view: View) -> Observation {
        // A selected row and an editable field can both report focus.
        let mut focused = self.elements.iter().filter(|e| e.focused);
        let focused = match (focused.next(), focused.next()) {
            (Some(one), None) => Some(one.control.reference.clone()),
            _ => None,
        };
        Observation {
            view: view.id,
            controls: self.elements.iter().map(|e| e.control.clone()).collect(),
            focused,
            image: view.image,
            partial: view.partial,
        }
    }

    pub async fn perform(&mut self, command: Command) -> Result<Outcome, Failure> {
        let Command::Perform(operation) = command else {
            if self.directed {
                return Err(Failure::Refused);
            }
            self.check(false).await?;
            return Ok(Outcome::Checked);
        };
        match operation {
            Operation::Inspect { find, image } => {
                if self.surface.is_none() {
                    self.elements.clear();
                }
                let picture = if image {
                    Picture::Window
                } else {
                    Picture::None
                };
                let view = self.read(find, picture).await?;
                Ok(Outcome::Observed {
                    observation: self.observation(view),
                })
            }
            Operation::Crop { view, region } => {
                let basis = self
                    .image
                    .as_ref()
                    .filter(|c| !c.is_old() && c.frame.contains(&view, region))
                    .ok_or(Failure::StaleView)?;
                let picture = Picture::Crop {
                    id: basis.id.clone(),
                    region,
                };
                let view = self.read(None, picture).await?;
                Ok(Outcome::Observed {
                    observation: self.observation(view),
                })
            }
            Operation::Act {
                control,
                change,
                expect,
            } => self.act(&control, change, expect).await,
            Operation::ClickAt { .. } | Operation::Drag { .. } => self.pixels(&operation).await,
            Operation::Wait {
                control,
                expect,
                seconds,
            } => {
                if self.last_sent.as_ref() != Some(&control)
                    && !self.elements.iter().any(|e| e.control.reference == control)
                {
                    return Err(Failure::StaleView);
                }
                self.readback(&control, &expect, Duration::from_secs(u64::from(seconds)))
                    .await
            }
            Operation::Stop {} => Err(Failure::Refused),
        }
    }

    async fn prepare(&mut self, input: Input) -> Result<(), Failure> {
        #[cfg(target_os = "macos")]
        activity::defer(self.window, input).await?;
        self.check(matches!(input, Input::Pixels)).await?;
        #[cfg(target_os = "macos")]
        activity::confirm(self.window, input)?;
        Ok(())
    }

    fn identified(&self, reference: &str) -> Result<&Element, Failure> {
        let element = self
            .elements
            .iter()
            .find(|e| e.control.reference == reference)
            .ok_or(Failure::StaleView)?;
        let id = element.identity().ok_or(Failure::Unsupported)?;
        if !matches!(unique(&self.elements).get(&id), Some(Some(_))) {
            return Err(Failure::StaleView);
        }
        Ok(element)
    }

    async fn act(
        &mut self,
        reference: &str,
        change: Action,
        expect: Option<String>,
    ) -> Result<Outcome, Failure> {
        if self.surface.as_ref().is_none_or(|s| s.truncated) {
            return Err(Failure::StaleView);
        }
        let before = self.identified(reference)?;
        if before.control.read_only || before.control.enabled == Some(false) {
            return Err(Failure::Unsupported);
        }
        let check = match &change {
            Action::Click {
                expect_ref: Some(other),
            } => self.identified(other)?.control.reference.clone(),
            _ => reference.to_owned(),
        };
        if let Action::Set { value } = &change
            && matches_value(&before.control, value)
        {
            return self.unchanged(reference, value, expect.as_deref()).await;
        }
        if !self.directed {
            let input = match before.control.role.as_str() {
                "AXMenuButton" | "AXMenuBarItem" | "AXMenuItem" | "AXPopUpButton"
                | "AXComboBox" => Input::Menu,
                _ => Input::Control,
            };
            self.prepare(input).await?;
        } else if matches!(change, Action::Set { .. }) {
            self.check(false).await?;
        }
        self.image = None;
        let current = self.identified(reference)?;
        let Request {
            name,
            args,
            expected,
        } = Request::of(change, current, expect)?;
        let effect = self
            .dispatch(name, args)
            .await
            .inspect_err(|_| self.elements.clear())?;
        if effect == Effect::Sent
            && let Some(expected) = expected
        {
            self.readback(&check, &expected, VERIFY_FOR)
                .await
                .map_err(|_| Failure::OutcomeUnknown)
        } else {
            let observation = self.after().await?;
            self.last_sent = Some(reference.to_owned());
            Ok(Outcome::Applied {
                effect,
                observation: Some(observation),
            })
        }
    }

    /// The control has the value already. A fresh look has to say the same.
    async fn unchanged(
        &mut self,
        reference: &str,
        value: &str,
        expect: Option<&str>,
    ) -> Result<Outcome, Failure> {
        let view = self.read(self.query.clone(), Picture::None).await?;
        let current = self.current(reference).ok_or(Failure::StaleView)?;
        if current.control.enabled == Some(false)
            || !matches_value(&current.control, value)
            || expect.is_some_and(|e| !matches_value(&current.control, e))
        {
            return Err(Failure::StaleView);
        }
        Ok(Outcome::Applied {
            effect: Effect::Unchanged,
            observation: Some(self.observation(view)),
        })
    }

    async fn after(&mut self) -> Result<Observation, Failure> {
        let view = self
            .read(self.query.clone(), Picture::None)
            .await
            .map_err(|_| Failure::OutcomeUnknown)?;
        Ok(self.observation(view))
    }

    async fn readback(
        &mut self,
        before: &str,
        expected: &str,
        limit: Duration,
    ) -> Result<Outcome, Failure> {
        let started = Instant::now();
        let mut delay = Duration::from_millis(40);
        let max_delay = Duration::from_millis(if limit <= VERIFY_FOR { 80 } else { 400 });
        loop {
            let view = self.read(self.query.clone(), Picture::None).await?;
            let current = self.current(before);
            let verified = current.is_some_and(|e| matches_value(&e.control, expected));
            if verified || current.is_none() || started.elapsed() >= limit {
                return Ok(Outcome::Applied {
                    effect: if verified {
                        Effect::Verified
                    } else {
                        Effect::NotObserved
                    },
                    observation: Some(self.observation(view)),
                });
            }
            tokio::time::sleep(delay.min(limit.saturating_sub(started.elapsed()))).await;
            delay = (delay * 2).min(max_delay);
        }
    }

    fn current(&self, before: &str) -> Option<&Element> {
        self.elements.iter().find(|e| e.control.follows(before))
    }

    async fn pixels(&mut self, operation: &Operation) -> Result<Outcome, Failure> {
        let basis = self.image.as_ref().ok_or(Failure::StaleView)?;
        if basis.is_old() {
            return Err(Failure::StaleView);
        }
        let path = operation
            .pixels_in(&basis.frame)
            .ok_or(Failure::StaleView)?;
        self.prepare(Input::Pixels).await?;
        let current = self.image.take().ok_or(Failure::StaleView)?;
        self.elements.clear();
        let mut args = json!({"delivery_mode":"background", "capture_id":current.id});
        let name = if let [at] = path {
            args["x"] = json!(at.x);
            args["y"] = json!(at.y);
            "click"
        } else {
            args["path"] = json!(path.iter().map(|p| [p.x, p.y]).collect::<Vec<_>>());
            "drag"
        };
        let effect = self.dispatch(name, args).await?;
        Ok(Outcome::Applied {
            effect,
            observation: Some(self.after().await?),
        })
    }
}
