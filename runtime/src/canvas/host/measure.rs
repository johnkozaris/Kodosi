//! Where an element of a page is, for the pointer of an agent and for a mark.

use std::{path::PathBuf, sync::Arc, time::Duration};

use serde_json::Value;
use shared_browser::Window;

use super::{
    browser::page_of,
    browser_agent::{AgentBrowser, QUICK_LIMIT, Run},
};
use crate::{canvas::MOST_SIDE, text::Text};

const FRAME_OFFSET_JS: &str = "(()=>{let x=0,y=0,w=window;try{while(w&&w!==w.top){const f=w.frameElement;if(!f)return{x:0,y:0,crossOrigin:true};const r=f.getBoundingClientRect(),s=w.parent.getComputedStyle(f);x+=r.left+(parseFloat(s.borderLeftWidth)||0)+(parseFloat(s.paddingLeft)||0);y+=r.top+(parseFloat(s.borderTopWidth)||0)+(parseFloat(s.paddingTop)||0);w=w.parent}return{x,y,crossOrigin:false,page:w.location.href}}catch{return{x:0,y:0,crossOrigin:true}}})()";

type Area = (f64, f64, f64, f64);
/// An area with the page that it was measured on, or why there is none.
type Measured<T> = Result<(T, Option<String>), String>;

/// The page that the browser of a canvas shows, as agent-browser reaches it.
pub(super) struct Page {
    pub(super) agent: Arc<AgentBrowser>,
    pub(super) window: Window,
    pub(super) folder: PathBuf,
}

impl Page {
    pub(super) async fn run(&self, arguments: &[String], limit: Duration) -> Result<Run, Text> {
        let driver = self.window.driver();
        self.agent.run(&self.folder, arguments, driver, limit).await
    }

    /// Where the frame of the last element begins in the window. Nothing for a page of another
    /// origin, which does not say.
    async fn frame(&self) -> Option<(f64, f64, Option<String>)> {
        let arguments = ["eval".into(), "--json".into(), FRAME_OFFSET_JS.into()];
        let run = self.run(&arguments, QUICK_LIMIT).await;
        let found = run
            .ok()
            .filter(|run| run.code == 0)
            .and_then(|run| serde_json::from_str::<Value>(run.output.trim()).ok())
            .unwrap_or_default();
        let data = &found["data"];
        let result = data.get("result").filter(|result| result.is_object());
        let frame = result.unwrap_or(data);
        if frame["crossOrigin"] == true {
            return None;
        }
        let side = |name: &str| frame[name].as_f64().unwrap_or(0.0);
        let page = frame["page"].as_str().map(|href| page_of(href).to_owned());
        Some((side("x"), side("y"), page))
    }

    /// Finds an element in the page of the window, also when a frame holds it.
    async fn area(&self, target: &str) -> Result<Measured<Area>, Text> {
        let boxed = self.run(&box_arguments(target), QUICK_LIMIT).await?;
        if boxed.code != 0 {
            return Ok(Err(boxed.output));
        }
        let Some((left, top, page)) = self.frame().await else {
            return Ok(Err(format!(
                "Cannot measure {target} inside a cross-origin iframe. Run `kodosi browser frame main` and highlight the iframe element instead."
            )));
        };
        let found = serde_json::from_str::<Value>(boxed.output.trim()).unwrap_or_default();
        let side = |name: &str| found["data"][name].as_f64();
        let area = side("x")
            .zip(side("y"))
            .zip(side("width").zip(side("height")));
        Ok(area
            .map(|((x, y), (width, height))| ((x + left, y + top, width, height), page))
            .ok_or_else(|| nothing_visible(target)))
    }

    /// Leave visible controls in place. The driver would scroll to an offscreen control on click.
    pub(super) async fn target(&self, target: &str) -> Option<(u32, u32, u32, u32)> {
        let (area, _) = self.area(target).await.ok()?.ok()?;
        if let Some(bounds) = visible(area, self.size()) {
            return Some(bounds);
        }
        let (_, _, width, height) = area;
        if width < 1.0 || height < 1.0 {
            return None;
        }
        self.mark(target).await.ok()?.ok().map(|(bounds, _)| bounds)
    }

    /// Brings an element into view, and says which part of the window it takes.
    pub(super) async fn mark(&self, target: &str) -> Result<Measured<(u32, u32, u32, u32)>, Text> {
        let scroll = ["scrollintoview".into(), "--".into(), target.to_owned()];
        let scrolled = self.run(&scroll, QUICK_LIMIT).await?;
        if scrolled.code != 0 {
            return Ok(Err(scrolled.output));
        }
        let measured = self.area(target).await?;
        Ok(measured.and_then(|(area, page)| {
            visible(area, self.size())
                .map(|area| (area, page))
                .ok_or_else(|| nothing_visible(target))
        }))
    }

    fn size(&self) -> (u32, u32) {
        let state = self.window.state();
        let state = state.borrow();
        (state.width, state.height)
    }
}

fn nothing_visible(target: &str) -> String {
    format!("Could not find a visible area for {target}.")
}

fn visible(
    (left, top, width, height): Area,
    (across, down): (u32, u32),
) -> Option<(u32, u32, u32, u32)> {
    let span = |from: f64, length: f64, most: u32| {
        let most = f64::from(most.min(MOST_SIDE));
        let (start, end) = (from.clamp(0.0, most), (from + length).clamp(0.0, most));
        let first = start.floor();
        (end - start >= 1.0).then(|| (first as u32, (end.ceil() - first) as u32))
    };
    let (left, width) = span(left, width, across)?;
    let (top, height) = span(top, height, down)?;
    Some((left, top, width, height))
}

pub(super) fn box_arguments(target: &str) -> [String; 4] {
    // get box treats -- as a selector. CSS whitespace keeps a literal selector from becoming a driver flag.
    let selector = if target.starts_with('-') {
        format!(" {target}")
    } else {
        target.to_owned()
    };
    ["--json".into(), "get".into(), "box".into(), selector]
}
