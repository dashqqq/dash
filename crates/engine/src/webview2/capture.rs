//! What a page uses of the camera, the microphone and the screen, and when that ends.
//!
//! The engine says when a page may begin, and never when it has stopped. So dash looks for the
//! tracks themselves. Looking for them is slow for the page, and is done once; after that only
//! the found ones are asked. They are held weakly: a page that lets go of one ends it.
//!
//! A page could hide its tracks from this. It can harm only its own icon that way: what
//! Windows shows for a camera or a microphone in use does not depend on it.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use serde_json::{Value, json};
use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2;

use super::check::{devtools, value_of};
use crate::Capture;

/// Of everything that could hold a track, what holds one that comes from a device or a screen,
/// and not what a call brings or a page makes. A track that the page never touched by itself
/// is found only through what holds it.
const FROM_HERE: &str = "function() { \
    const kinds = [MediaStreamTrack, MediaStream, window.RTCPeerConnection || MediaStream]; \
    const found = []; \
    for (const it of this) try { \
        if (kinds.some(kind => it instanceof kind) && TRACKS(it).length) \
            found.push(new WeakRef(it)); \
    } catch {} \
    return found; }";

const WHICH: &str = "function() { let found = 0; for (const held of this) { \
    const it = held.deref(); \
    if (it) for (const track of TRACKS(it)) \
        found |= 'displaySurface' in track.getSettings() ? 4 : track.kind === 'video' ? 1 : 2; \
    } return found; }";

const TRACKS: &str = "(it => (it instanceof MediaStreamTrack ? [it] \
    : it instanceof MediaStream ? it.getTracks() \
    : it.getSenders().map(sender => sender.track)).filter(track => { \
        if (!track || track.readyState !== 'live') return false; \
        const about = track.getSettings(); \
        return 'groupId' in about || 'displaySurface' in about; }))";

/// Of one view.
#[derive(Default)]
pub struct Tracks {
    held: RefCell<Option<String>>,
    /// They were seen in the main page, so they are not in a frame that dash cannot look into.
    seen: Cell<bool>,
}

impl Tracks {
    /// The page begins to use something. What is known may miss it.
    pub fn forget(&self) {
        self.held.take();
    }

    /// Another document is there.
    pub fn restart(&self) {
        self.held.take();
        self.seen.set(false);
    }
}

fn id_of(answer: Option<Value>, name: &str) -> Option<String> {
    let id = answer?.get(name)?.get("objectId")?.as_str()?.to_owned();
    Some(id)
}

fn which(core: &ICoreWebView2, held: &str, done: impl FnOnce(Option<Capture>) + 'static) {
    let ask = json!({
        "objectId": held,
        "functionDeclaration": WHICH.replace("TRACKS", TRACKS),
        "returnByValue": true,
        "silent": true,
    });
    devtools(core, "Runtime.callFunctionOn", ask, move |answer| {
        let found = answer.and_then(value_of).and_then(|found| found.as_u64());
        done(found.map(|found| Capture {
            camera: found & 1 != 0,
            microphone: found & 2 != 0,
            screen: found & 4 != 0,
        }));
    });
}

/// `done` gets `None` if dash cannot tell.
pub fn ask(
    core: &ICoreWebView2,
    tracks: Rc<Tracks>,
    has_frames: bool,
    done: impl FnOnce(Option<Capture>) + 'static,
) {
    let held = tracks.held.borrow().clone();
    let Some(held) = held else {
        return search(core, tracks, has_frames, done);
    };
    let page = core.clone();
    which(core, &held, move |found| match found {
        Some(found) if found.is_any() => done(Some(found)),
        // The page may go on with a copy.
        _ => search(&page, tracks, has_frames, done),
    });
}

fn search(
    core: &ICoreWebView2,
    tracks: Rc<Tracks>,
    has_frames: bool,
    done: impl FnOnce(Option<Capture>) + 'static,
) {
    /// Everything that would keep a track alive, so it is let go at once.
    const FOUND: &str = "dash-tracks";
    const HELD: &str = "dash-capture";
    tracks.held.take();
    let finish = move |tracks: &Tracks, found: Option<Capture>| match found {
        Some(found) if found.is_any() => {
            tracks.seen.set(true);
            done(Some(found));
        }
        Some(_) if has_frames && !tracks.seen.get() => done(None),
        found => done(found),
    };
    let page = core.clone();
    let release = move |core: &ICoreWebView2, group: &str| {
        let group = json!({ "objectGroup": group });
        devtools(core, "Runtime.releaseObjectGroup", group, |_| {});
    };
    release(core, HELD);
    let prototype = json!({ "expression": "EventTarget.prototype", "objectGroup": FOUND });
    devtools(core, "Runtime.evaluate", prototype, move |answer| {
        let Some(prototype) = id_of(answer, "result") else {
            return finish(&tracks, None);
        };
        let query = json!({ "prototypeObjectId": prototype, "objectGroup": FOUND });
        let core = page.clone();
        devtools(&page, "Runtime.queryObjects", query, move |answer| {
            let Some(all) = id_of(answer, "objects") else {
                release(&core, FOUND);
                return finish(&tracks, None);
            };
            let ask = json!({
                "objectId": all,
                "functionDeclaration": FROM_HERE.replace("TRACKS", TRACKS),
                "objectGroup": HELD,
                "silent": true,
            });
            let page = core.clone();
            devtools(&core, "Runtime.callFunctionOn", ask, move |answer| {
                release(&page, FOUND);
                let failed = answer
                    .as_ref()
                    .is_none_or(|answer| answer.get("exceptionDetails").is_some());
                let Some(held) = id_of(answer, "result").filter(|_| !failed) else {
                    return finish(&tracks, None);
                };
                which(&page, &held.clone(), move |found| {
                    if found.is_some_and(Capture::is_any) {
                        tracks.held.replace(Some(held));
                    }
                    finish(&tracks, found);
                });
            });
        });
    });
}
