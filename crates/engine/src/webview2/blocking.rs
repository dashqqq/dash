//! Turns uBlock Origin Lite on and off, the only extension dash uses.
//!
//! The engine keeps an added extension in its profile, also after a restart. The
//! sites without blocking are the extension's own list. Only a page of the extension
//! may change that, so dash opens one where nobody sees it.

use std::{
    path::PathBuf,
    rc::Rc,
    time::{Duration, Instant},
};

use serde_json::{Value, json};
use webview2_com::{
    BrowserExtensionEnableCompletedHandler, Microsoft::Web::WebView2::Win32::*,
    NavigationCompletedEventHandler, ProfileAddBrowserExtensionCompletedHandler,
    ProfileGetBrowserExtensionsCompletedHandler,
};
use windows::{
    Win32::Foundation::{E_FAIL, E_POINTER},
    core::{HSTRING, Interface, Result},
};

use super::{ReadyView, Shared, View, check, read_bool, read_string};
use crate::{
    BlockState, Blocking, EngineCommand, EngineEvent, HostWindow, ViewCommand, ViewId, ViewRect,
};

const NAME: &str = "uBlock Origin Lite";
/// The hidden page. No tab or download uses this number.
pub(super) const VIEW: ViewId = ViewId(u64::MAX);
/// A small file of the extension, without scripts of its own.
const PAGE: &str = "manifest.json";
/// Adding the extension takes a second or two.
const LIMIT: Duration = Duration::from_secs(30);

#[derive(Default)]
pub(super) struct Blocker {
    /// What dash wants, until work on it starts.
    next: Option<Blocking>,
    /// The work in hand, and since when.
    busy: Option<(u64, Instant)>,
    /// The user has changed something, and it is not in force yet.
    changing: bool,
    count: u64,
}

impl Blocker {
    pub(super) fn is_changing(&self) -> bool {
        self.changing
    }
}

type Extensions = Vec<(ICoreWebView2BrowserExtension, bool)>;

impl Shared {
    pub(super) fn block(self: &Rc<Self>, blocking: Blocking) {
        {
            let blocker = &mut self.inner.borrow_mut().blocker;
            // At the start the engine still has what it had, and nobody needs to wait.
            blocker.changing |= blocking.host.is_some();
            blocker.next = Some(blocking);
        }
        self.continue_blocking();
    }

    /// Starts on what is wanted, if nothing else is in hand and there is a page
    /// through which the engine's profile can be reached.
    pub(super) fn continue_blocking(self: &Rc<Self>) {
        let (wanted, hidden) = {
            let inner = self.inner.borrow();
            if inner.blocker.busy.is_some() {
                return;
            }
            let Some(wanted) = inner.blocker.next.clone() else {
                return;
            };
            (
                wanted,
                inner
                    .views
                    .get(&VIEW)
                    .map(|view| matches!(view, View::Ready(_))),
            )
        };
        let core = match (wanted.host, hidden) {
            // At the start, the first tab will do.
            (None, _) => match self.normal_view() {
                Some(core) => core,
                None => return,
            },
            (Some(_), Some(true)) => match self.hidden_view() {
                Some(view) => view.core,
                None => return,
            },
            // It calls again once the page is there.
            (Some(_), Some(false)) => return,
            (Some(host), None) => return self.open_hidden(host),
        };
        let work = {
            let blocker = &mut self.inner.borrow_mut().blocker;
            blocker.next = None;
            blocker.count += 1;
            blocker.busy = Some((blocker.count, Instant::now()));
            blocker.count
        };
        let started = profile(&core).and_then(|profile| self.look(work, profile, wanted));
        self.or_fail(work, started);
    }

    /// A page that nobody sees, to reach the engine's profile. `tidy_blocking` closes it.
    pub(super) fn open_hidden(self: &Rc<Self>, host: HostWindow) {
        if self.inner.borrow().views.contains_key(&VIEW) {
            return;
        }
        self.execute(EngineCommand::Create {
            id: VIEW,
            host,
            url: super::EMPTY_PAGE.into(),
            rect: ViewRect::default(),
            visible: false,
            popup: None,
            private: false,
        });
    }

    fn hidden_view(&self) -> Option<ReadyView> {
        match self.inner.borrow().views.get(&VIEW) {
            Some(View::Ready(view)) => Some(view.clone()),
            _ => None,
        }
    }

    fn is_current(&self, work: u64) -> bool {
        let inner = self.inner.borrow();
        inner.blocker.busy.is_some_and(|(busy, _)| busy == work)
    }

    /// Ends the work, unless it has ended before.
    fn finish(self: &Rc<Self>, work: u64, state: BlockState) {
        if !self.is_current(work) {
            return;
        }
        let more = {
            let blocker = &mut self.inner.borrow_mut().blocker;
            blocker.busy = None;
            blocker.next.is_some()
        };
        if more {
            self.continue_blocking();
            return;
        }
        self.inner.borrow_mut().blocker.changing = false;
        self.send(EngineEvent::BlockingChanged(state));
    }

    fn or_fail(self: &Rc<Self>, work: u64, result: Result<()>) {
        if let Err(error) = result {
            tracing::error!(%error, "the ad blocker could not be changed");
            self.finish(work, BlockState::Failed);
        }
    }

    /// Closes the hidden page after the work. This cannot happen in `finish`, which
    /// runs inside a call from that page: the engine would crash.
    ///
    /// Also gives up on work that takes too long, for example because the page of the
    /// extension stopped.
    pub(super) fn tidy_blocking(self: &Rc<Self>) {
        let (busy, waiting) = {
            let blocker = &self.inner.borrow().blocker;
            let clears = !self.inner.borrow().clearing.is_empty();
            (blocker.busy, blocker.next.is_some() || clears)
        };
        if busy.is_none() && !waiting && self.hidden_view().is_some() {
            self.execute(EngineCommand::Destroy(VIEW));
        }
        if let Some((work, since)) = busy
            && since.elapsed() > LIMIT
        {
            tracing::error!("the ad blocker did not answer");
            self.finish(work, BlockState::Failed);
        }
    }

    /// Finds out whether it is there already.
    fn look(
        self: &Rc<Self>,
        work: u64,
        profile: ICoreWebView2Profile7,
        wanted: Blocking,
    ) -> Result<()> {
        let shared = self.clone();
        let of = profile.clone();
        let found =
            ProfileGetBrowserExtensionsCompletedHandler::create(Box::new(move |result, list| {
                let next = result
                    .and_then(|()| read(list))
                    .and_then(|found| shared.switch(work, &of, wanted, found));
                shared.or_fail(work, next);
                Ok(())
            }));
        // SAFETY: A live profile. The handler is reference counted and runs on this
        // thread.
        unsafe { profile.GetBrowserExtensions(&found) }
    }

    fn switch(
        self: &Rc<Self>,
        work: u64,
        profile: &ICoreWebView2Profile7,
        wanted: Blocking,
        found: Extensions,
    ) -> Result<()> {
        let there = found.into_iter().next();
        let (extension, enabled) = match (there, wanted.folder.clone()) {
            (None, None) => {
                self.finish(work, BlockState::Off);
                return Ok(());
            }
            (Some((extension, enabled)), None) => {
                if !enabled {
                    self.finish(work, BlockState::Off);
                    return Ok(());
                }
                let shared = self.clone();
                return enable(&extension, false, move |result| {
                    let done = result.map(|()| shared.finish(work, BlockState::Off));
                    shared.or_fail(work, done);
                });
            }
            (Some(there), Some(_)) if !wanted.again => there,
            (_, Some(folder)) => return self.add(work, profile, wanted, folder),
        };
        if enabled {
            return self.tell_sites(work, &extension, wanted);
        }
        let shared = self.clone();
        let of = extension.clone();
        enable(&extension, true, move |result| {
            let next = result.and_then(|()| shared.tell_sites(work, &of, wanted));
            shared.or_fail(work, next);
        })
    }

    fn add(
        self: &Rc<Self>,
        work: u64,
        profile: &ICoreWebView2Profile7,
        wanted: Blocking,
        folder: PathBuf,
    ) -> Result<()> {
        let shared = self.clone();
        let added =
            ProfileAddBrowserExtensionCompletedHandler::create(Box::new(move |result, added| {
                let next = result
                    .and_then(|()| added.ok_or_else(|| E_POINTER.into()))
                    .and_then(|extension| shared.tell_sites(work, &extension, wanted));
                shared.or_fail(work, next);
                Ok(())
            }));
        // SAFETY: A live profile. The string outlives the call.
        unsafe { profile.AddBrowserExtension(&HSTRING::from(folder.as_os_str()), &added) }
    }

    /// Opens the extension's page and hands over the sites without blocking.
    fn tell_sites(
        self: &Rc<Self>,
        work: u64,
        extension: &ICoreWebView2BrowserExtension,
        wanted: Blocking,
    ) -> Result<()> {
        let Some(sites) = wanted.sites else {
            self.finish(work, BlockState::On);
            return Ok(());
        };
        let view = self.hidden_view().ok_or(E_FAIL)?;
        // SAFETY: `read_string` passes a valid out pointer.
        let id = read_string(|out| unsafe { extension.Id(out) })?;
        let page = format!("chrome-extension://{id}/{PAGE}");
        let shared = self.clone();
        let expected = page.clone();
        let loaded = NavigationCompletedEventHandler::create(Box::new(move |core, _| {
            let Some(core) = core else { return Ok(()) };
            // SAFETY: `read_string` passes a valid out pointer.
            let source = read_string(|out| unsafe { core.Source(out) })?;
            if source != expected || !shared.is_current(work) {
                return Ok(());
            }
            let shared = shared.clone();
            let sites = sites.clone();
            let params = json!({
                "expression": message(&sites),
                "awaitPromise": true,
                "returnByValue": true,
            });
            check::devtools(&core, "Runtime.evaluate", params, move |answer| {
                let kept = answer.and_then(check::value_of);
                let state = match kept.is_some_and(|kept| has_exactly(&kept, &sites)) {
                    true => BlockState::On,
                    false => BlockState::Failed,
                };
                if state == BlockState::Failed {
                    tracing::error!("the ad blocker did not take the list of sites");
                }
                shared.finish(work, state);
            });
            Ok(())
        }));
        let mut token = 0;
        // SAFETY: A live view. The handler is reference counted and runs on this
        // thread.
        unsafe { view.core.add_NavigationCompleted(&loaded, &mut token) }?;
        self.run(VIEW, &view, ViewCommand::Navigate(page));
        Ok(())
    }
}

/// Everything is blocked in uBlock's normal mode, except on these sites.
fn message(sites: &[String]) -> String {
    let message = json!({
        "what": "setFilteringModeDetails",
        "modes": { "none": sites, "basic": [], "optimal": ["all-urls"], "complete": [] },
    });
    format!("chrome.runtime.sendMessage({message})")
}

fn has_exactly(kept: &Value, sites: &[String]) -> bool {
    let all = |name: &str| -> Option<Vec<&str>> {
        let list = kept[name].as_array()?;
        let mut list: Vec<_> = list.iter().filter_map(Value::as_str).collect();
        list.sort_unstable();
        Some(list)
    };
    let mut wanted: Vec<_> = sites.iter().map(String::as_str).collect();
    wanted.sort_unstable();
    all("none") == Some(wanted) && all("optimal") == Some(vec!["all-urls"])
}

fn profile(core: &ICoreWebView2) -> Result<ICoreWebView2Profile7> {
    // SAFETY: A getter on a live view.
    unsafe { core.cast::<ICoreWebView2_13>()?.Profile() }?.cast()
}

fn read(list: Option<ICoreWebView2BrowserExtensionList>) -> Result<Extensions> {
    let mut found = Vec::new();
    let Some(list) = list else { return Ok(found) };
    let mut count = 0;
    // SAFETY: A valid out pointer.
    unsafe { list.Count(&mut count) }?;
    for index in 0..count {
        // SAFETY: The index is in range.
        let extension = unsafe { list.GetValueAtIndex(index) }?;
        // SAFETY: `read_string` passes a valid out pointer.
        if read_string(|out| unsafe { extension.Name(out) })? == NAME {
            // SAFETY: `read_bool` passes a valid out pointer.
            let enabled = read_bool(|out| unsafe { extension.IsEnabled(out) })?;
            found.push((extension, enabled));
        }
    }
    Ok(found)
}

fn enable(
    extension: &ICoreWebView2BrowserExtension,
    enabled: bool,
    done: impl FnOnce(Result<()>) + 'static,
) -> Result<()> {
    let mut done = Some(done);
    let handler = BrowserExtensionEnableCompletedHandler::create(Box::new(move |result| {
        if let Some(done) = done.take() {
            done(result);
        }
        Ok(())
    }));
    // SAFETY: A live extension. The handler is reference counted and runs on this
    // thread.
    unsafe { extension.Enable(enabled, &handler) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_of_sites_cannot_become_code() {
        let text = message(&["a\"});alert(1);({\"".into()]);
        assert!(text.contains(r#"["a\"});alert(1);({\""]"#), "{text}");
    }

    #[test]
    fn the_answer_must_hold_the_same_sites() {
        let sites = ["b.example".to_owned(), "a.example".to_owned()];
        let kept = |none: Value| json!({ "none": none, "optimal": ["all-urls"] });
        assert!(has_exactly(
            &kept(json!(["a.example", "b.example"])),
            &sites
        ));
        assert!(!has_exactly(&kept(json!(["a.example"])), &sites));
        assert!(!has_exactly(&json!({ "none": [], "optimal": [] }), &[]));
        assert!(!has_exactly(&Value::Null, &[]));
    }
}
