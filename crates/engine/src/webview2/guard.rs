//! What pages in an agent's window cannot do without the user.
//!
//! dash asks before the agent presses something that looks as if it sends. But a page can
//! give a button any name. So nothing leaves a page here either: a form waits for the
//! user, and what a script sends in the background is refused, except for one request
//! right after the user has agreed to a step, to the site that the question named. Reading
//! stays possible.
//!
//! The engine does not show dash what goes through WebSocket, WebTransport and WebRTC. So
//! pages here do not have them: they are gone before the first script of a page, a frame or a
//! worker runs. Where names lead is the work of `gate`.
//!
//! Not covered: what a page puts into an address that it only reads. See `docs/AGENT.md`.

use std::{
    cell::Cell,
    collections::{HashMap, HashSet},
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};

use serde_json::{Value, json};
use webview2_com::{
    AddScriptToExecuteOnDocumentCreatedCompletedHandler,
    CallDevToolsProtocolMethodCompletedHandler, DevToolsProtocolEventReceivedEventHandler,
    LaunchingExternalUriSchemeEventHandler, Microsoft::Web::WebView2::Win32::*,
    NavigationStartingEventHandler, ScriptDialogOpeningEventHandler,
    WebResourceRequestedEventHandler,
};
use windows::{
    Win32::{
        Foundation::{GlobalFree, HGLOBAL},
        Networking::WinHttp::{
            WINHTTP_CURRENT_USER_IE_PROXY_CONFIG, WinHttpGetIEProxyConfigForCurrentUser,
        },
    },
    core::{HSTRING, Interface, Result, w},
};

use super::{ReadyView, Shared, check, read_string};
use crate::{EngineEvent, Guard, Held, HoldId, PopupId, ViewId, gate::Gate, is_local};

/// How long one yes counts, if the page does not send anything sooner.
const STEP: Duration = Duration::from_secs(5);

/// Every way to talk to somebody that dash would not see. Shared and service workers live
/// apart from the page, where dash comes too late.
const SILENCE: &str = "for (const name of ['WebSocket', 'WebSocketStream', 'WebTransport', \
    'RTCPeerConnection', 'webkitRTCPeerConnection', 'SharedWorker']) delete globalThis[name]; \
    if (globalThis.Navigator) delete Navigator.prototype.serviceWorker;";
/// The same in a worker, which also may not begin another one. The engine adds some of them only
/// later, so their places are taken for good.
const SILENT_WORKER: &str = "for (const name of ['WebSocket', 'WebSocketStream', 'WebTransport', \
    'RTCPeerConnection', 'Worker', 'SharedWorker']) Object.defineProperty(globalThis, name, \
    { value: undefined, writable: false, configurable: false }); true";

/// What the user has said about something that sends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Agreed {
    No,
    Yes,
    /// To this step, but not to this site.
    Elsewhere,
}

#[derive(Default)]
pub(super) struct State {
    now: Guard,
    since: Option<Instant>,
    /// The newest view when the user agreed. What the step opens is newer.
    newest: u64,
    /// The step also wanted to send to a site that the question did not name.
    strayed: bool,
    /// Hosts with ports on the user's network that they agreed to.
    local: HashSet<String>,
    held: HashMap<HoldId, Waiting>,
    /// The way out. Not there if Windows has a proxy, which looks names up itself.
    pub gate: Option<Arc<Gate>>,
}

struct Waiting {
    view: ViewId,
    what: Kept,
}

enum Kept {
    Request(
        ICoreWebView2WebResourceRequestedEventArgs,
        ICoreWebView2Deferral,
        ICoreWebView2WebResourceResponse,
    ),
    Download(
        ICoreWebView2DownloadStartingEventArgs,
        ICoreWebView2Deferral,
        u32,
    ),
}

impl State {
    /// The user uses the page themself.
    pub(super) fn is_open(&self) -> bool {
        self.now == Guard::Open
    }

    /// Whether this may be sent. One yes is for one thing, so it is used up then.
    fn uses(&mut self, view: ViewId, url: &str) -> Agreed {
        match &self.now {
            Guard::Closed => Agreed::No,
            Guard::Open => Agreed::Yes,
            Guard::Step(one, named) => {
                let in_time = self.since.is_some_and(|since| since.elapsed() < STEP);
                if !in_time || (view != *one && view.0 <= self.newest) {
                    return Agreed::No;
                }
                if site(url) == named {
                    self.now = Guard::Closed;
                    return Agreed::Yes;
                }
                // One more question, and not one for each of its sites.
                match std::mem::replace(&mut self.strayed, true) {
                    true => Agreed::No,
                    false => Agreed::Elsewhere,
                }
            }
        }
    }

    pub(super) fn allow(&mut self, site: String) {
        if let Some(gate) = &self.gate {
            gate.allow(&site);
        }
        self.local.insert(site);
    }

    fn knows(&self, url: &str) -> bool {
        self.now == Guard::Open || !is_web_local(url) || self.local.contains(site(url))
    }
}

/// The host and port of an address.
fn site(url: &str) -> &str {
    let after = url.split_once("://").map_or("", |(_, rest)| rest);
    let site = after.split(['/', '?', '#', '\\']).next().unwrap_or("");
    site.rsplit('@').next().unwrap_or("")
}

fn host(site: &str) -> &str {
    match site.rfind(':') {
        Some(at) if !site.ends_with(']') => &site[..at],
        _ => site,
    }
}

const ATTACH: &str = "Target.setAutoAttach";

fn attach() -> Value {
    json!({ "autoAttach": true, "waitForDebuggerOnStart": true, "flatten": true })
}

/// Sends a developer-tools command to a worker or a frame.
fn in_session(
    core: &ICoreWebView2,
    session: &str,
    method: &str,
    params: Value,
    done: impl FnOnce(Option<Value>) + 'static,
) {
    let done = Cell::new(Some(done));
    let handler =
        CallDevToolsProtocolMethodCompletedHandler::create(Box::new(move |result, json| {
            let value = result.ok().and_then(|()| serde_json::from_str(&json).ok());
            if let Some(done) = done.take() {
                done(value);
            }
            Ok(())
        }));
    let (session, method) = (HSTRING::from(session), HSTRING::from(method));
    let params = HSTRING::from(params.to_string());
    let sent = core.cast::<ICoreWebView2_11>().and_then(|core| {
        // SAFETY: A live view on its own thread. The strings outlive the call.
        unsafe { core.CallDevToolsProtocolMethodForSession(&session, &method, &params, &handler) }
    });
    if let Err(error) = sent {
        tracing::warn!(%error, "a worker of an agent's page did not hear dash");
    }
}

/// Whether Windows sends connections through a proxy, or asks a script about each.
fn has_proxy() -> bool {
    let mut config = WINHTTP_CURRENT_USER_IE_PROXY_CONFIG::default();
    // SAFETY: A valid out pointer.
    if unsafe { WinHttpGetIEProxyConfigForCurrentUser(&mut config) }.is_err() {
        return false;
    }
    let texts = [
        config.lpszProxy,
        config.lpszProxyBypass,
        config.lpszAutoConfigUrl,
    ];
    let has = !config.lpszProxy.is_null() || !config.lpszAutoConfigUrl.is_null();
    for text in texts.into_iter().filter(|text| !text.is_null()) {
        // SAFETY: Windows gave these to the caller to free, and nobody uses them any more.
        unsafe { GlobalFree(Some(HGLOBAL(text.0.cast()))) }.unwrap_or_default();
    }
    has
}

fn is_web_local(url: &str) -> bool {
    let scheme = url.split(':').next().unwrap_or("");
    let web = ["http", "https", "ws", "wss"];
    web.iter().any(|it| scheme.eq_ignore_ascii_case(it)) && is_local(host(site(url)))
}

impl Shared {
    pub(super) fn set_guard(&self, guard: Guard) {
        let mut inner = self.inner.borrow_mut();
        let newest = inner.views.keys().map(|view| view.0).max().unwrap_or(0);
        let state = &mut inner.guard;
        let is_open = guard == Guard::Open;
        state.now = guard;
        state.strayed = false;
        state.since = Some(Instant::now());
        state.newest = newest;
        if let Some(gate) = &state.gate {
            gate.allow_everything(is_open);
        }
    }

    /// The flags for an engine whose every connection goes through dash.
    pub(super) fn open_gate(&self) -> Result<Vec<String>> {
        // This does not weaken anything: it only closes a way around the gate.
        let mut flags = vec!["--disable-quic".to_owned()];
        if has_proxy() {
            tracing::warn!("Windows has a proxy, so it decides where names lead");
            return Ok(flags);
        }
        let events = self.events.clone();
        let told = move |site: &str, place| {
            let site = site.to_owned();
            let _ = events.unbounded_send(EngineEvent::LeadsInside { site, place });
        };
        let gate = Gate::open(self.options.names.clone(), told)?;
        flags.push(format!("--proxy-server=http://127.0.0.1:{}", gate.port()));
        // Also for this PC, which the engine leaves out otherwise.
        flags.push("--proxy-bypass-list=<-loopback>".into());
        let state = &mut self.inner.borrow_mut().guard;
        // The engine begins with the first page, and the user may have agreed to that one.
        state.local.iter().for_each(|site| gate.allow(site));
        gate.allow_everything(state.is_open());
        state.gate = Some(gate);
        Ok(flags)
    }

    /// Before the first page is opened. See the top of this file.
    fn silence(&self, view: &ReadyView) -> Result<()> {
        let core = view.core.clone();
        let attached =
            DevToolsProtocolEventReceivedEventHandler::create(Box::new(move |_, args| {
                let Some(args) = args else { return Ok(()) };
                // SAFETY: `read_string` passes a valid out pointer.
                let json = read_string(|out| unsafe { args.ParameterObjectAsJson(out) })?;
                let json: Value = serde_json::from_str(&json).unwrap_or_default();
                let session = json["sessionId"].as_str().unwrap_or_default().to_owned();
                let go_on = {
                    let (core, session) = (core.clone(), session.clone());
                    move |_: Option<Value>| {
                        let go = "Runtime.runIfWaitingForDebugger";
                        in_session(&core, &session, go, json!({}), |_| {});
                    }
                };
                // They wait until dash is done. If something goes wrong they wait forever, which
                // is the safe side.
                if json["targetInfo"]["type"] == "iframe" {
                    // A frame of another site has its own workers.
                    in_session(&core, &session, ATTACH, attach(), go_on);
                } else {
                    let script = json!({ "expression": SILENT_WORKER, "returnByValue": true });
                    in_session(&core, &session, "Runtime.evaluate", script, move |done| {
                        if done.and_then(check::value_of) == Some(Value::Bool(true)) {
                            go_on(None);
                        }
                    });
                }
                Ok(())
            }));
        let added =
            AddScriptToExecuteOnDocumentCreatedCompletedHandler::create(Box::new(|result, _| {
                result
            }));
        let mut token = 0;
        // SAFETY: Live objects on their own thread. The strings outlive the calls.
        unsafe {
            view.core
                .GetDevToolsProtocolEventReceiver(w!("Target.attachedToTarget"))?
                .add_DevToolsProtocolEventReceived(&attached, &mut token)?;
            view.core
                .AddScriptToExecuteOnDocumentCreated(&HSTRING::from(SILENCE), &added)?;
        }
        check::devtools(&view.core, ATTACH, attach(), |done| {
            if done.is_none() {
                tracing::error!("workers of an agent's page could not be watched");
            }
        });
        Ok(())
    }

    pub(super) fn guard(self: &Rc<Self>, id: ViewId, view: &ReadyView) -> Result<()> {
        self.silence(view)?;
        let mut token = 0;
        let shared = Rc::downgrade(self);
        let asked = WebResourceRequestedEventHandler::create(Box::new(move |core, args| {
            match (shared.upgrade(), core, args) {
                (Some(shared), Some(core), Some(args)) => shared.look_at_request(id, &core, args),
                _ => Ok(()),
            }
        }));
        let shared = Rc::downgrade(self);
        let starting = NavigationStartingEventHandler::create(Box::new(move |_, args| {
            let (Some(shared), Some(args)) = (shared.upgrade(), args) else {
                return Ok(());
            };
            // SAFETY: `read_string` passes a valid out pointer.
            let url = read_string(|out| unsafe { args.Uri(out) })?;
            if !shared.inner.borrow().guard.knows(&url) {
                // SAFETY: Plain setter on live event arguments.
                unsafe { args.SetCancel(true) }?;
                shared.send(EngineEvent::LocalRefused(id, url));
            }
            Ok(())
        }));
        let external = LaunchingExternalUriSchemeEventHandler::create(Box::new(|_, args| {
            if let Some(args) = args {
                // Another program starts only for the user, never for an agent.
                // SAFETY: Plain setter on live event arguments.
                unsafe { args.SetCancel(true) }?;
            }
            Ok(())
        }));
        // A message of the page looks like one of the program, so here it has none. "OK" and
        // "Cancel" are answered with "Cancel", and a page cannot keep the agent from leaving.
        let dialog = ScriptDialogOpeningEventHandler::create(Box::new(|_, args| {
            if let Some(args) = args {
                let mut kind = COREWEBVIEW2_SCRIPT_DIALOG_KIND::default();
                // SAFETY: Live event arguments and a valid out pointer.
                unsafe { args.Kind(&mut kind) }?;
                if kind == COREWEBVIEW2_SCRIPT_DIALOG_KIND_BEFOREUNLOAD {
                    // SAFETY: Live event arguments.
                    unsafe { args.Accept() }?;
                }
            }
            Ok(())
        }));
        // SAFETY: As in `subscribe`. The string is static.
        unsafe {
            view.core
                .Settings()?
                .SetAreDefaultScriptDialogsEnabled(false)?;
            view.core.add_ScriptDialogOpening(&dialog, &mut token)?;
            view.core
                .cast::<ICoreWebView2_22>()?
                .AddWebResourceRequestedFilterWithRequestSourceKinds(
                    w!("*"),
                    COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL,
                    COREWEBVIEW2_WEB_RESOURCE_REQUEST_SOURCE_KINDS_ALL,
                )?;
            view.core.add_WebResourceRequested(&asked, &mut token)?;
            view.core.add_NavigationStarting(&starting, &mut token)?;
            view.core
                .cast::<ICoreWebView2_18>()?
                .add_LaunchingExternalUriScheme(&external, &mut token)
        }
    }

    fn look_at_request(
        &self,
        id: ViewId,
        core: &ICoreWebView2,
        args: ICoreWebView2WebResourceRequestedEventArgs,
    ) -> Result<()> {
        // SAFETY: Live event arguments.
        let request = unsafe { args.Request() }?;
        // SAFETY: `read_string` passes a valid out pointer.
        let method = read_string(|out| unsafe { request.Method(out) })?;
        // SAFETY: As above.
        let url = read_string(|out| unsafe { request.Uri(out) })?;
        let mut context = COREWEBVIEW2_WEB_RESOURCE_CONTEXT::default();
        // SAFETY: A valid out pointer.
        unsafe { args.ResourceContext(&mut context) }?;
        let is_page = context == COREWEBVIEW2_WEB_RESOURCE_CONTEXT_DOCUMENT;
        let reads = ["GET", "HEAD", "OPTIONS"].contains(&method.to_ascii_uppercase().as_str());
        // Only notes for the site, such as who reads what. They do not use up a yes.
        let is_note = context == COREWEBVIEW2_WEB_RESOURCE_CONTEXT_PING;
        let (knows, agreed) = {
            let guard = &mut self.inner.borrow_mut().guard;
            let knows = guard.knows(&url);
            let agreed = match knows {
                false => Agreed::No,
                true if reads || guard.is_open() => Agreed::Yes,
                true if is_note => Agreed::No,
                true => guard.uses(id, &url),
            };
            (knows, agreed)
        };
        if agreed == Agreed::Yes {
            return Ok(());
        }
        // SAFETY: A getter on a live view.
        let environment = unsafe { core.cast::<ICoreWebView2_2>()?.Environment() }?;
        // "204" leaves the page that is there where it is.
        let (status, reason) = if is_page {
            (204, "No Content")
        } else {
            (403, "Forbidden")
        };
        // SAFETY: A live environment. The strings outlive the call.
        let refusal = unsafe {
            environment.CreateWebResourceResponse(
                None,
                status,
                &HSTRING::from(reason),
                &HSTRING::new(),
            )
        }?;
        if knows && (is_page || agreed == Agreed::Elsewhere) {
            // SAFETY: Live event arguments.
            let deferral = unsafe { args.GetDeferral() }?;
            self.hold(id, Held::Send, url, Kept::Request(args, deferral, refusal));
            return Ok(());
        }
        // SAFETY: Live event arguments and a live response.
        unsafe { args.SetResponse(&refusal) }?;
        self.send(EngineEvent::HeldBack(id, url));
        Ok(())
    }

    /// The engine sends the first request of a new window before the guard is reliably there,
    /// and that can be a form. So the page gets no window. Only the address opens in a new tab,
    /// which is guarded from the start.
    pub(super) fn open_guarded(
        &self,
        opener: ViewId,
        args: &ICoreWebView2NewWindowRequestedEventArgs,
        url: String,
    ) -> Result<()> {
        // SAFETY: Plain setter on live event arguments.
        unsafe { args.SetHandled(true) }?;
        // dash opens it itself, so the engine does not check what this page may link to.
        if !crate::may_open(&url) {
            self.send(EngineEvent::PopupBlocked { opener, url });
            return Ok(());
        }
        let popup = {
            let mut inner = self.inner.borrow_mut();
            inner.next_number += 1;
            // Nothing waits under this number.
            PopupId(inner.next_number)
        };
        self.send(EngineEvent::PopupRequested {
            opener,
            popup,
            url,
            background: false,
        });
        Ok(())
    }

    pub(super) fn hold_download(
        self: &Rc<Self>,
        id: ViewId,
        args: ICoreWebView2DownloadStartingEventArgs,
        writer: u32,
    ) -> Result<()> {
        if self.inner.borrow().guard.now == Guard::Open {
            return self.download_starting(id, &args, writer);
        }
        // SAFETY: Live event arguments.
        let (operation, deferral) = unsafe {
            // Nothing of the engine's own appears while the user is asked.
            args.SetHandled(true)?;
            (args.DownloadOperation()?, args.GetDeferral()?)
        };
        // SAFETY: `read_string` passes a valid out pointer.
        let url = read_string(|out| unsafe { operation.Uri(out) })?;
        // SAFETY: As above.
        let path = read_string(|out| unsafe { args.ResultFilePath(out) })?;
        let name = path.rsplit('\\').next().unwrap_or_default().to_owned();
        let kept = Kept::Download(args, deferral, writer);
        self.hold(id, Held::Download(name), url, kept);
        Ok(())
    }

    fn hold(&self, id: ViewId, what: Held, url: String, kept: Kept) {
        let hold = {
            let mut inner = self.inner.borrow_mut();
            inner.next_number += 1;
            let hold = HoldId(inner.next_number);
            let waiting = Waiting {
                view: id,
                what: kept,
            };
            inner.guard.held.insert(hold, waiting);
            hold
        };
        self.send(EngineEvent::Held {
            id,
            hold,
            what,
            url,
        });
    }

    pub(super) fn answer_hold(self: &Rc<Self>, hold: HoldId, yes: bool) {
        let Some(waiting) = self.inner.borrow_mut().guard.held.remove(&hold) else {
            return;
        };
        let result = match waiting.what {
            Kept::Request(args, deferral, refusal) => {
                // SAFETY: The deferral keeps the arguments alive.
                unsafe {
                    let refused = if yes {
                        Ok(())
                    } else {
                        args.SetResponse(&refusal)
                    };
                    refused.and(deferral.Complete())
                }
            }
            Kept::Download(args, deferral, writer) => {
                let begun = if yes {
                    self.download_starting(waiting.view, &args, writer)
                } else {
                    // SAFETY: The deferral keeps the arguments alive.
                    unsafe { args.SetCancel(true) }
                };
                // SAFETY: A live object.
                begun.and(unsafe { deferral.Complete() })
            }
        };
        if let Err(error) = result {
            tracing::warn!(%error, "what waited for an answer could not go on");
        }
    }

    /// Whatever still waits in a view that closes is refused.
    pub(super) fn drop_holds(self: &Rc<Self>, id: ViewId) {
        let held: Vec<_> = {
            let inner = self.inner.borrow();
            let held = inner.guard.held.iter();
            held.filter(|(_, waiting)| waiting.view == id)
                .map(|(&hold, _)| hold)
                .collect()
        };
        for hold in held {
            self.answer_hold(hold, false);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_yes_counts_for_one_page_and_what_it_opens() {
        let mut state = State {
            now: Guard::Step(ViewId(2), "a.example".into()),
            since: Some(Instant::now()),
            newest: 3,
            ..State::default()
        };
        let url = "https://a.example/send";
        assert_eq!(state.uses(ViewId(1), url), Agreed::No);
        assert_eq!(state.uses(ViewId(3), url), Agreed::No);
        assert_eq!(state.uses(ViewId(4), url), Agreed::Yes);
        // That was the one thing.
        assert_eq!(state.uses(ViewId(4), url), Agreed::No);
        state.now = Guard::Step(ViewId(2), "a.example".into());
        assert_eq!(state.uses(ViewId(2), url), Agreed::Yes);
        assert_eq!(state.uses(ViewId(2), url), Agreed::No);
        state.now = Guard::Step(ViewId(2), "a.example".into());
        state.since = Instant::now().checked_sub(STEP);
        assert!(state.since.is_none() || state.uses(ViewId(2), url) == Agreed::No);
        state.now = Guard::Closed;
        assert_eq!(state.uses(ViewId(2), url), Agreed::No);
    }

    #[test]
    fn a_yes_counts_for_the_site_that_was_named() {
        let mut state = State {
            now: Guard::Step(ViewId(2), "a.example".into()),
            since: Some(Instant::now()),
            newest: 3,
            ..State::default()
        };
        // Another one is asked about once, and the yes is still there for the one it named.
        assert_eq!(
            state.uses(ViewId(2), "https://b.example/"),
            Agreed::Elsewhere
        );
        assert_eq!(state.uses(ViewId(2), "https://c.example/"), Agreed::No);
        assert_eq!(state.uses(ViewId(2), "https://a.example/"), Agreed::Yes);
    }

    #[test]
    fn the_own_network_needs_a_yes_for_exactly_that_place() {
        let mut state = State::default();
        assert!(state.knows("https://example.com/"));
        assert!(state.knows("data:text/plain,x"));
        for url in [
            "http://127.0.0.1:3000/a",
            "HTTP://192.168.1.1",
            "http://me@localhost/",
            "http://[::1]:80/",
            "http://example.com@10.0.0.1/",
        ] {
            assert!(!state.knows(url), "{url}");
        }
        state.local.insert("127.0.0.1:3000".into());
        assert!(state.knows("http://127.0.0.1:3000/b"));
        assert!(!state.knows("http://127.0.0.1:3001/"));
        assert!(!state.knows("http://127.0.0.1/"));
        assert_eq!(site("http://a.example/x@127.0.0.1"), "a.example");
        assert_eq!(site("http://evil.example\\@127.0.0.1/"), "evil.example");
    }
}
