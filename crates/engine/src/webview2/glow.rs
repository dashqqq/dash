//! The colors of a playing video, for the light around the page.
//!
//! This uses developer-tools commands on the main page only. They do not count as
//! a click by the user, and no frame object is involved. The script lives in an
//! isolated world, and only that world gets the function that calls dash.

use std::{cell::Cell, rc::Rc};

use serde_json::{Value, json};
use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2;

use super::check::devtools;
use crate::Colors;

pub const CALLED: &str = "Runtime.bindingCalled";

pub const WORLD: &str = "dash";
const BINDING: &str = "dashVideo";

/// Where the script runs in the current document, once it does.
pub type World = Rc<Cell<Option<i64>>>;

/// Starts the script in the current document, or makes it report again.
pub fn watch(core: &ICoreWebView2, world: World) {
    world.set(None);
    let core_too = core.clone();
    isolated(core, WORLD, move |id| {
        let Some(id) = id else { return };
        let page = core_too.clone();
        // Only this world gets it, not the page.
        let binding = json!({ "name": BINDING, "executionContextId": id });
        devtools(&core_too, "Runtime.addBinding", binding, move |added| {
            if added.is_some() {
                world.set(Some(id));
                let script = include_str!("glow.js").replace("BINDING", BINDING);
                run(&page, id, &script, |_| {});
            }
        });
    });
}

/// A world of this name in the current document, where the page has no influence. The same
/// one again if it exists already.
pub fn isolated(
    core: &ICoreWebView2,
    name: &'static str,
    done: impl FnOnce(Option<i64>) + 'static,
) {
    let page = core.clone();
    devtools(core, "Page.getFrameTree", json!({}), move |tree| {
        let Some(frame) = tree.as_ref().and_then(main_frame) else {
            return done(None);
        };
        let place = json!({ "frameId": frame, "worldName": name });
        devtools(&page, "Page.createIsolatedWorld", place, move |made| {
            done(made.and_then(|made| made.get("executionContextId")?.as_i64()));
        });
    });
}

/// `done` gets `None` if there is nothing to read.
pub fn read(core: &ICoreWebView2, world: &World, done: impl FnOnce(Option<Colors>) + 'static) {
    match world.get() {
        Some(id) => run(core, id, "dashGlow.read()", |value| {
            done(value.as_ref().and_then(colors));
        }),
        None => done(None),
    }
}

/// What the script tells of the videos in its page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Report {
    /// The user watches one.
    Watched(bool),
    /// Some video began, which may be only a preview.
    Film,
}

/// What it says, if this really is a report from the script.
pub fn called(event: &Value, world: &World) -> Option<Report> {
    let ours = event.get("name")? == BINDING
        && event
            .get("executionContextId")?
            .as_i64()
            .is_some_and(|id| Some(id) == world.get());
    match event.get("payload")?.as_str()? {
        "plays" if ours => Some(Report::Watched(true)),
        "stopped" if ours => Some(Report::Watched(false)),
        "film" if ours => Some(Report::Film),
        _ => None,
    }
}

pub fn run(
    core: &ICoreWebView2,
    world: i64,
    script: &str,
    done: impl FnOnce(Option<Value>) + 'static,
) {
    let params = json!({
        "expression": script,
        "contextId": world,
        "returnByValue": true,
        "silent": true,
        "userGesture": false,
    });
    devtools(core, "Runtime.evaluate", params, |answer| {
        done(answer.and_then(super::check::value_of));
    });
}

fn main_frame(tree: &Value) -> Option<String> {
    Some(
        tree.get("frameTree")?
            .get("frame")?
            .get("id")?
            .as_str()?
            .to_owned(),
    )
}

/// The numbers come from a page, so anything but three valid colors is refused.
fn colors(value: &Value) -> Option<Colors> {
    fn exactly<T: Copy, const N: usize>(
        value: &Value,
        read: impl Fn(&Value) -> Option<T>,
    ) -> Option<[T; N]> {
        let parts = value.as_array()?.iter().map(read);
        parts.collect::<Option<Vec<T>>>()?.try_into().ok()
    }
    exactly(value, |color| {
        exactly(color, |part| u8::try_from(part.as_u64()?).ok())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_three_valid_colors_are_accepted() {
        let good = json!([[0, 1, 2], [3, 4, 5], [6, 7, 255]]);
        assert_eq!(colors(&good), Some([[0, 1, 2], [3, 4, 5], [6, 7, 255]]));
        for bad in [
            json!(null),
            json!([]),
            json!([[0, 0, 0], [0, 0, 0]]),
            json!([[0, 0, 0], [0, 0, 0], [0, 0, 256]]),
            json!([[0, 0, 0], [0, 0, 0], [0, 0, -1]]),
            json!([[0, 0, 0], [0, 0, 0], [0, 0, 1.5]]),
            json!([[0, 0, 0], [0, 0, 0], [0, 0, "1"]]),
            json!([[0, 0, 0], [0, 0, 0], [0, 0, 0], [0, 0, 0]]),
        ] {
            assert_eq!(colors(&bad), None, "{bad}");
        }
    }

    #[test]
    fn reports_from_elsewhere_are_ignored() {
        let world: World = Rc::new(Cell::new(Some(7)));
        let event = |name, id, payload| json!({ "name": name, "executionContextId": id, "payload": payload });
        assert_eq!(
            called(&event(BINDING, 7, "plays"), &world),
            Some(Report::Watched(true))
        );
        assert_eq!(
            called(&event(BINDING, 7, "stopped"), &world),
            Some(Report::Watched(false))
        );
        assert_eq!(
            called(&event(BINDING, 7, "film"), &world),
            Some(Report::Film)
        );
        assert_eq!(called(&event(BINDING, 8, "plays"), &world), None);
        assert_eq!(called(&event("other", 7, "plays"), &world), None);
        assert_eq!(called(&event(BINDING, 7, "?"), &world), None);
    }
}
