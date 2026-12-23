use std::{
    io::Write,
    sync::Arc,
    time::{Duration, Instant},
};

use base64::{
    Engine as _,
    engine::{Simd, general_purpose::PAD},
};
use cua_driver_contract::{ActionDeliveryMode, ActionEffect, ActionRoute};
use cua_driver_sdk::{
    ConfiguredDriverOptions, CuaDriver, CuaDriverSession, RuntimeAuthorizationOptions,
    SessionPermissionMode::Bounded, ToolResult, TrustedSessionOptions,
};
use desktop::{
    Action, Command, Effect, Failure, Image, MAX_CONTROLS, MAX_REPLY, Observation, Open, Operation,
    Outcome, Point, Rect, Window, is_toggle,
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

#[cfg(target_os = "macos")]
mod activity;
mod controls;

use controls::{Element, Projection, Surface, checked, matches_value, project, rect, unique};

const IMAGE_EDGE: u32 = 2048;
const VERIFY_FOR: Duration = Duration::from_millis(750);

#[derive(Clone, Copy)]
enum Input {
    Control,
    Menu,
    Pixels,
}

struct Capture {
    view: String,
    width: u32,
    height: u32,
    id: String,
    bounds: Rect,
    at: Instant,
    digest: [u8; 32],
}

impl Capture {
    fn matches(&self, fresh: &Self) -> bool {
        self.view == fresh.view
            && self.at.elapsed() <= Duration::from_secs(30)
            && self.width == fresh.width
            && self.height == fresh.height
            && self.bounds == fresh.bounds
            && self.digest == fresh.digest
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
            claude_code_compatibility: false,
            authorization: RuntimeAuthorizationOptions {
                allowed_modes: vec![Bounded],
                compatibility_mode: Bounded,
                compatibility_capability_manifest_path: Some(path.clone()),
                compatibility_bounded_manifest_path: None,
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
                bounded_manifest_path: None,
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
            return Err(match result.error_code.as_deref() {
                Some("user_busy") => Failure::UserBusy,
                Some("desktop_busy") => Failure::Busy,
                Some(
                    "stale_element_token"
                    | "stale_snapshot"
                    | "stale_target"
                    | "stale_revision"
                    | "stale_capture",
                ) => Failure::StaleView,
                Some("window_id_not_found" | "window_owner_pid_mismatch") => Failure::TargetGone,
                Some("background_unavailable" | "background_occluded" | "unsupported") => {
                    Failure::Unsupported
                }
                Some("permission_denied" | "invalid_arguments") => Failure::Refused,
                _ => Failure::OutcomeUnknown,
            });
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
        let action = result.action.ok_or(Failure::OutcomeUnknown)?;
        if action.route == ActionRoute::GlobalInput
            || action
                .delivery
                .as_ref()
                .is_some_and(|d| d.mode == ActionDeliveryMode::Foreground)
        {
            return Err(Failure::OutcomeUnknown);
        }
        match action.effect {
            ActionEffect::Refused => Err(Failure::Refused),
            ActionEffect::Partial | ActionEffect::SuspectedNoop => Ok(Effect::NotObserved),
            ActionEffect::Confirmed | ActionEffect::Unverifiable => Ok(Effect::Sent),
        }
    }

    async fn read(&mut self, find: Option<String>, image: bool) -> Result<View, Failure> {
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
        if self.surface.is_none() || image && self.image.is_none() {
            return Err(Failure::StaleView);
        }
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

    async fn sample(&mut self, image: bool) -> Result<View, Failure> {
        let mut args = json!({
            "include_screenshot":image, "tree_format":"elements", "max_elements":MAX_CONTROLS,
        });
        if image {
            args["max_image_dimension"] = json!(IMAGE_EDGE);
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
            if surface.protected
                || body["screenshot_composited"] == true
                || body["screenshot_frame_valid"] == false
                || body["screenshot_file_path"].is_string()
                || body["frame_suppressed"] == true
                || body["truncated"] == true
                || body["observations_truncated"] == true
                || body["truncation_reason"].is_string()
                || body["on_current_space"] == false
                || result.degraded
                || result.images.len() != 1
            {
                return Err(Failure::Refused);
            }
            let picture = result
                .images
                .into_iter()
                .next()
                .ok_or(Failure::Unsupported)?;
            if picture.data_base64.len() > MAX_REPLY / 2 || picture.mime_type != "image/png" {
                return Err(Failure::Refused);
            }
            let dimension = |name: &str| {
                body[name]
                    .as_u64()
                    .and_then(|n| u32::try_from(n).ok())
                    .filter(|n| (1..=IMAGE_EDGE).contains(n))
                    .ok_or(Failure::Unsupported)
            };
            let width = dimension("screenshot_width")?;
            let height = dimension("screenshot_height")?;
            let bytes = Simd::standard(PAD)
                .decode(&picture.data_base64)
                .map_err(|_| Failure::Refused)?;
            if !bytes.starts_with(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR")
                || bytes.get(16..20) != Some(&width.to_be_bytes())
                || bytes.get(20..24) != Some(&height.to_be_bytes())
                || !bytes.ends_with(b"\0\0\0\0IEND\xaeB`\x82")
            {
                return Err(Failure::Refused);
            }
            let bounds = rect(&body["window_bounds"]).ok_or(Failure::Unsupported)?;
            let id = body["capture_id"]
                .as_str()
                .filter(|id| !id.is_empty())
                .ok_or(Failure::Unsupported)?;
            let capture = Capture {
                view: view.clone(),
                width,
                height,
                bounds,
                id: id.to_owned(),
                at: self.image.as_ref().map_or_else(Instant::now, |old| old.at),
                digest: Sha256::digest(bytes).into(),
            };
            if self
                .image
                .as_ref()
                .is_some_and(|old| !old.matches(&capture))
            {
                return Err(Failure::StaleView);
            }
            self.image = Some(capture);
            Some(Image {
                width,
                height,
                mime: picture.mime_type,
                data: picture.data_base64,
            })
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
        Observation {
            view: view.id,
            controls: self.elements.iter().map(|e| e.control.clone()).collect(),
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
                let view = self.read(find, image).await?;
                Ok(Outcome::Observed {
                    observation: self.observation(view),
                })
            }
            Operation::Act {
                control,
                change,
                expect,
            } => self.act(&control, change, expect).await,
            Operation::ClickAt { view, at } => self.pixels(&view, at, None).await,
            Operation::Drag { view, from, to } => self.pixels(&view, from, Some(to)).await,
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
            let view = self.read(self.query.clone(), false).await?;
            let current = self.current(reference).ok_or(Failure::StaleView)?;
            if current.control.enabled == Some(false)
                || !matches_value(&current.control, value)
                || expect
                    .as_deref()
                    .is_some_and(|e| !matches_value(&current.control, e))
            {
                return Err(Failure::StaleView);
            }
            return Ok(Outcome::Applied {
                effect: Effect::Unchanged,
                observation: Some(self.observation(view)),
            });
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
        let mut args = json!({"element_token": current.token});
        let mut expected = expect;
        let name = match change {
            Action::Click { .. } => "click",
            Action::Set { value } => {
                expected.get_or_insert_with(|| value.clone());
                if is_toggle(&current.control.role) {
                    if checked(&value).is_none()
                        || current.control.value.as_deref().and_then(checked).is_none()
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

    async fn after(&mut self) -> Result<Observation, Failure> {
        let view = self
            .read(self.query.clone(), false)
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
            let view = self.read(self.query.clone(), false).await?;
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

    async fn pixels(
        &mut self,
        view: &str,
        at: Point,
        end: Option<Point>,
    ) -> Result<Outcome, Failure> {
        let basis = self.image.as_ref().ok_or(Failure::StaleView)?;
        let within = |point: Point| point.x < basis.width && point.y < basis.height;
        if basis.view != view
            || !within(at)
            || !end.is_none_or(within)
            || basis.at.elapsed() > Duration::from_secs(30)
        {
            return Err(Failure::StaleView);
        }
        self.prepare(Input::Pixels).await?;
        let current = self.image.take().ok_or(Failure::StaleView)?;
        self.elements.clear();
        let mut args = json!({"delivery_mode":"background"});
        let name = if let Some(to) = end {
            args["from_x"] = json!(at.x);
            args["from_y"] = json!(at.y);
            args["to_x"] = json!(to.x);
            args["to_y"] = json!(to.y);
            "drag"
        } else {
            args["capture_id"] = json!(current.id);
            args["x"] = json!(at.x);
            args["y"] = json!(at.y);
            "click"
        };
        let effect = self.dispatch(name, args).await?;
        Ok(Outcome::Applied {
            effect,
            observation: Some(self.after().await?),
        })
    }
}
