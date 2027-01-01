//! Questions to a page: what would sleeping lose, and where is it scrolled to?
//!
//! These scripts only read, except that `WOULD_ASK` runs the page's own code. They
//! open no channel from the page to dash. A page could give false answers, but
//! only about itself.

use std::{
    cell::RefCell,
    hash::{BuildHasher, RandomState},
    rc::{Rc, Weak},
    sync::LazyLock,
};

use serde_json::{Value, json};
use webview2_com::{
    AddScriptToExecuteOnDocumentCreatedCompletedHandler,
    CallDevToolsProtocolMethodCompletedHandler, ExecuteScriptCompletedHandler,
    Microsoft::Web::WebView2::Win32::*,
};
use windows::core::{HSTRING, IUnknown, Interface, PCWSTR};

use crate::{Filled, Login, PageCheck, PageLink, wipe};

const MOST_LINKS: usize = 3000;

/// Did the user type or choose something here that would be lost? `watch.js`
/// knows. Where it did not run, or a page replaced its whole document, the
/// engine's own counters answer, and any input at all counts.
const EDITED: &str = r#"(() => {
    const box = {};
    dispatchEvent(new CustomEvent('EVENT_NAME', { detail: box }));
    if ('unsaved' in box) return box.unsaved !== false;
    const count = name => performance.eventCounts.get(name) || 0;
    if (count('input') + count('drop') > 0) return true;
    const editor = document.designMode === 'on' || document.querySelector('[contenteditable]');
    if (editor && count('keydown') > 0) return true;
    const entry = performance.getEntriesByType('navigation')[0];
    if (!entry || entry.type === 'navigate') return false;
    return !![...document.querySelectorAll('input, textarea')].some(field =>
        field.type !== 'hidden' &&
        (field.value !== field.defaultValue || field.checked !== field.defaultChecked));
})()"#;

const MAIN_PAGE: &str = r#"(() => ({
    unsaved: EDITED,
    pdf: document.contentType === 'application/pdf',
    linked: window.opener !== null,
    calls: typeof RTCPeerConnection === 'function',
}))()"#;

/// Runs the page's own "Leave this page?" code and returns whether it would ask.
/// Like the engine, it does not bother a page that the user never touched.
const WOULD_ASK: &str = r#"(() => {
    if (!navigator.userActivation.hasBeenActive) return false;
    const event = document.createEvent('BeforeUnloadEvent');
    event.initEvent('beforeunload', false, true);
    dispatchEvent(event);
    return !!event.defaultPrevented || event.returnValue !== '';
})()"#;

/// A name that pages cannot guess. New each time dash starts.
fn event_name() -> &'static str {
    static NAME: LazyLock<String> = LazyLock::new(|| {
        let random = || RandomState::new().hash_one(0_u8);
        format!("dash-{:016x}{:016x}", random(), random())
    });
    &NAME
}

/// Makes a new view note what the user edits. Call it before the first page.
pub fn watch(core: &ICoreWebView2) -> windows::core::Result<()> {
    let script = include_str!("watch.js").replace("EVENT_NAME", event_name());
    let done =
        AddScriptToExecuteOnDocumentCreatedCompletedHandler::create(Box::new(|result, _| {
            if let Err(error) = result {
                tracing::warn!(%error, "edits are only counted in this view");
            }
            Ok(())
        }));
    // SAFETY: A live view on its own thread. The string outlives the call.
    unsafe { core.AddScriptToExecuteOnDocumentCreated(&HSTRING::from(script), &done) }
}

/// Whether the last click asked for a new tab in the background.
const ASIDE: &str = r#"(() => {
    const box = {};
    dispatchEvent(new CustomEvent('EVENT_NAME', { detail: box }));
    return box.aside === true;
})()"#;

const IN_CALL: &str = "function() { return this.some(call => \
    ['connecting', 'connected', 'disconnected'].includes(call.connectionState)); }";

/// Only what a page cannot replace, so that it cannot answer with something endless.
const SCROLL: &str = "[location.href, scrollX | 0, scrollY | 0]";

/// Pages grow while they load, so this tries for a while. It gives up as soon as
/// the user does something.
const SCROLL_TO: &str = r#"((x, y) => {
    const end = performance.now() + 5000;
    const stop = new AbortController();
    for (const name of ['wheel', 'keydown', 'pointerdown', 'touchstart'])
        addEventListener(name, () => stop.abort(), { passive: true, capture: true, signal: stop.signal });
    const step = () => {
        if (stop.signal.aborted) return;
        scrollTo({ left: x, top: y, behavior: 'instant' });
        if (Math.abs(scrollY - y) < 2 || performance.now() > end) stop.abort();
        else setTimeout(step, 100);
    };
    step();
})"#;

type Done = Box<dyn FnOnce(Option<Value>)>;
type Waiting = RefCell<Option<Done>>;

thread_local! {
    /// What still waits for an answer, with the page that was asked.
    static WAITING: RefCell<Vec<(usize, Weak<Waiting>)>> = const { RefCell::new(Vec::new()) };
}

/// The same number for the same page, whichever of its interfaces is asked.
fn identity(core: &ICoreWebView2) -> usize {
    core.cast::<IUnknown>()
        .map_or(0, |page| page.as_raw() as usize)
}

/// Lets go of what still waits for an answer from this page. Call it right before the page
/// closes: the engine then never answers, and what waits often holds the page itself.
pub fn forget(core: &ICoreWebView2) {
    let page = identity(core);
    let gone: Vec<_> = WAITING.with_borrow_mut(|all| {
        let gone = all.extract_if(.., |(of, _)| *of == page);
        gone.filter_map(|(_, waiting)| waiting.upgrade()).collect()
    });
    for waiting in gone {
        // Dropped after the borrow: it can end the last use of a page.
        let done = waiting.borrow_mut().take();
        drop(done);
    }
}

fn wait_for(core: &ICoreWebView2, done: Done) -> Rc<Waiting> {
    let waiting = Rc::new(RefCell::new(Some(done)));
    let entry = (identity(core), Rc::downgrade(&waiting));
    WAITING.with_borrow_mut(|all| {
        all.retain(|(_, waiting)| waiting.strong_count() > 0);
        all.push(entry);
    });
    waiting
}

/// Sends one developer-tools command. `done` gets `None` if it failed.
pub fn devtools(
    core: &ICoreWebView2,
    method: &str,
    params: Value,
    done: impl FnOnce(Option<Value>) + 'static,
) {
    let params = HSTRING::from(params.to_string());
    send(core, method, PCWSTR(params.as_ptr()), done);
}

/// `params` is JSON that ends with a zero.
fn send(
    core: &ICoreWebView2,
    method: &str,
    params: PCWSTR,
    done: impl FnOnce(Option<Value>) + 'static,
) {
    let done = wait_for(core, Box::new(done));
    let answer = done.clone();
    let handler =
        CallDevToolsProtocolMethodCompletedHandler::create(Box::new(move |result, json| {
            let value = result.ok().and_then(|()| serde_json::from_str(&json).ok());
            let done = answer.borrow_mut().take();
            if let Some(done) = done {
                done(value);
            }
            Ok(())
        }));
    // SAFETY: A live view on its own thread. The strings outlive the call.
    let sent = unsafe { core.CallDevToolsProtocolMethod(&HSTRING::from(method), params, &handler) };
    if sent.is_err() {
        let done = done.borrow_mut().take();
        if let Some(done) = done {
            done(None);
        }
    }
}

/// Runs a script in the page and returns its value.
///
/// Never use `ICoreWebView2::ExecuteScript` for this. It counts as a click by the
/// user, which would let the page open windows and play sound by itself. The same
/// call on a frame does not.
fn evaluate(core: &ICoreWebView2, script: &str, done: impl FnOnce(Option<Value>) + 'static) {
    let params = json!({
        "expression": script,
        "returnByValue": true,
        "includeCommandLineAPI": true,
        "silent": true,
    });
    devtools(core, "Runtime.evaluate", params, |answer| {
        done(answer.and_then(value_of));
    });
}

pub fn value_of(mut answer: Value) -> Option<Value> {
    if answer.get("exceptionDetails").is_some() {
        return None;
    }
    Some(answer.get_mut("result")?.get_mut("value")?.take())
}

/// Asks the page and its frames whether they would warn before being left. This
/// closes nothing. `done` gets `None` if the page itself cannot answer.
pub fn would_ask(
    core: &ICoreWebView2,
    frames: Vec<ICoreWebView2Frame2>,
    done: impl FnOnce(Option<bool>) + 'static,
) {
    type Asking = (usize, Option<bool>, Option<Box<dyn FnOnce(Option<bool>)>>);
    let asking: Rc<RefCell<Asking>> = Rc::new(RefCell::new((
        frames.len() + 1,
        Some(false),
        Some(Box::new(done)),
    )));
    let answer = move |asks: Option<bool>| {
        let mut state = asking.borrow_mut();
        state.0 -= 1;
        state.1 = match (state.1, asks) {
            (Some(true), _) | (_, Some(true)) => Some(true),
            (Some(false), Some(false)) => Some(false),
            _ => None,
        };
        let result = state.1;
        let done = if state.0 == 0 { state.2.take() } else { None };
        drop(state);
        if let Some(done) = done {
            done(result);
        }
    };
    for frame in frames {
        let reply = answer.clone();
        let handler = ExecuteScriptCompletedHandler::create(Box::new(move |result, json| {
            // A frame that is gone has nothing to ask.
            reply(Some(result.is_ok() && json == "true"));
            Ok(())
        }));
        // SAFETY: As in `check`.
        if unsafe { frame.ExecuteScript(&HSTRING::from(WOULD_ASK), &handler) }.is_err() {
            answer(Some(false));
        }
    }
    evaluate(core, WOULD_ASK, move |asks| {
        answer(asks.and_then(|asks| asks.as_bool()));
    });
}

/// `done` is called once for the page and once for each frame.
pub fn aside(
    core: &ICoreWebView2,
    frames: Vec<ICoreWebView2Frame2>,
    done: impl Fn(bool) + Clone + 'static,
) {
    let script = ASIDE.replace("EVENT_NAME", event_name());
    for frame in frames {
        let done = done.clone();
        let handler = ExecuteScriptCompletedHandler::create(Box::new(move |result, json| {
            done(result.is_ok() && json == "true");
            Ok(())
        }));
        // SAFETY: As in `check`. A frame that is gone was not clicked just now.
        let _ = unsafe { frame.ExecuteScript(&HSTRING::from(script.as_str()), &handler) };
    }
    evaluate(core, &script, move |aside| {
        done(aside.and_then(|aside| aside.as_bool()) == Some(true));
    });
}

/// Collects the answers of the page and all its frames.
struct Asking {
    left: usize,
    result: Option<PageCheck>,
    done: Option<Box<dyn FnOnce(Option<PageCheck>)>>,
}

impl Asking {
    fn answer(asking: &Rc<RefCell<Self>>, change: impl FnOnce(&mut PageCheck) -> Option<()>) {
        let finished = {
            let mut asking = asking.borrow_mut();
            let clear = asking.result.as_mut().and_then(change).is_some();
            if !clear {
                asking.result = None;
            }
            asking.left -= 1;
            let result = asking.result;
            (asking.left == 0)
                .then(|| asking.done.take())
                .flatten()
                .map(|done| (done, result))
        };
        if let Some((done, result)) = finished {
            done(result);
        }
    }
}

/// `done` gets `None` if any part of the page could not answer.
pub fn check(
    core: &ICoreWebView2,
    frames: Vec<ICoreWebView2Frame2>,
    done: impl FnOnce(Option<PageCheck>) + 'static,
) {
    let asking = Rc::new(RefCell::new(Asking {
        left: frames.len() + 1,
        result: Some(PageCheck::default()),
        done: Some(Box::new(done)),
    }));
    let edited = EDITED.replace("EVENT_NAME", event_name());
    for frame in frames {
        let answer = asking.clone();
        let handler = ExecuteScriptCompletedHandler::create(Box::new(move |result, json| {
            let edited = result
                .ok()
                .and_then(|()| serde_json::from_str::<bool>(&json).ok());
            Asking::answer(&answer, |check| {
                check.unsaved |= edited?;
                Some(())
            });
            Ok(())
        }));
        // SAFETY: Frames are removed from the list when they are destroyed, and
        // the call fails cleanly otherwise.
        if unsafe { frame.ExecuteScript(&HSTRING::from(edited.as_str()), &handler) }.is_err() {
            Asking::answer(&asking, |_| None);
        }
    }

    let page = core.clone();
    evaluate(core, &MAIN_PAGE.replace("EDITED", &edited), move |answer| {
        let flag = |name: &str| answer.as_ref()?.get(name)?.as_bool();
        let told = (|| {
            Some((
                flag("unsaved")?,
                flag("pdf")?,
                flag("linked")?,
                flag("calls")?,
            ))
        })();
        let finish = move |call: Option<bool>| {
            Asking::answer(&asking, |check| {
                let (unsaved, pdf, linked, _) = told?;
                check.unsaved |= unsaved;
                check.pdf = pdf;
                check.linked = linked;
                check.call = call?;
                Some(())
            });
        };
        if told.is_some_and(|(_, _, _, calls)| calls) {
            in_call(page, finish);
        } else {
            finish(Some(false));
        }
    });
}

/// Looks for open call connections, also ones the page keeps to itself.
fn in_call(core: ICoreWebView2, done: impl FnOnce(Option<bool>) + 'static) {
    const GROUP: &str = "dash-check";
    let object = |answer: Option<Value>, name: &str| {
        let id = answer?.get(name)?.get("objectId")?.as_str()?.to_owned();
        Some(id)
    };
    let prototype = json!({ "expression": "RTCPeerConnection.prototype", "objectGroup": GROUP });
    let page = core.clone();
    devtools(&core, "Runtime.evaluate", prototype, move |answer| {
        let Some(prototype) = object(answer, "result") else {
            return done(None);
        };
        let query = json!({ "prototypeObjectId": prototype, "objectGroup": GROUP });
        let core = page.clone();
        devtools(&page, "Runtime.queryObjects", query, move |answer| {
            let Some(calls) = object(answer, "objects") else {
                return done(None);
            };
            let ask = json!({
                "objectId": calls,
                "functionDeclaration": IN_CALL,
                "returnByValue": true,
            });
            let page = core.clone();
            devtools(&core, "Runtime.callFunctionOn", ask, move |answer| {
                let release = json!({ "objectGroup": GROUP });
                devtools(&page, "Runtime.releaseObjectGroup", release, |_| {});
                done(answer.and_then(value_of).and_then(|value| value.as_bool()));
            });
        });
    });
}

/// The links of the page, each once.
pub fn read_links(core: &ICoreWebView2, done: impl FnOnce(Option<Vec<PageLink>>) + 'static) {
    evaluate(core, include_str!("links.js"), move |links| {
        // The page may have replaced what the script uses, so this can be anything.
        let links = links.and_then(|links| serde_json::from_str(links.as_str()?).ok());
        done(links.map(|links: Vec<(String, String, bool)>| {
            let web = |(url, ..): &(String, String, bool)| crate::may_open(url);
            let links = links.into_iter().filter(web).take(MOST_LINKS);
            links
                .map(|(url, words, is_file)| PageLink {
                    url,
                    words: words.chars().take(200).collect(),
                    is_file,
                })
                .collect()
        }));
    });
}

/// A few selected words on one line, outside of any field.
pub fn read_words(core: &ICoreWebView2, done: impl FnOnce(Option<String>) + 'static) {
    evaluate(core, include_str!("words.js"), move |words| {
        done(words.as_ref().and_then(Value::as_str).and_then(few_words));
    });
}

/// Not more than anybody would look for. Longer or several lines are no search.
fn few_words(selected: &str) -> Option<String> {
    let words = selected.trim();
    let fits = !words.is_empty() && words.chars().count() <= 100;
    (fits && !words.contains(char::is_control)).then(|| selected.to_owned())
}

/// What the page or its selection shows, as a tree. Nothing typed into a field is in it.
pub fn read_page(
    core: &ICoreWebView2,
    selected: bool,
    done: impl FnOnce(Option<String>) + 'static,
) {
    const LONGEST: usize = 64 << 20;
    let script = include_str!("article.js")
        .replace("SELECTED", &selected.to_string())
        .replace("CAREFUL", "false");
    evaluate(core, &script, move |tree| {
        let tree = tree.and_then(|tree| tree.as_str().map(str::to_owned));
        done(tree.filter(|tree| tree.len() <= LONGEST));
    });
}

/// Fills in a login, if the page is still of its site. Frames get nothing.
pub fn fill(core: &ICoreWebView2, login: &Login, done: impl FnOnce(Filled) + 'static) {
    // The page is compared with the site, so an encrypted site means an encrypted page.
    if !login.site.starts_with("https://") && !cfg!(feature = "http-for-tests") {
        return done(Filled::Moved);
    }
    let params = fill_params(login);
    let mut wide = Vec::with_capacity(params.len() + 1);
    wide.extend(params.encode_utf16());
    wide.push(0);
    wipe(&mut params.into_bytes());
    let text = PCWSTR(wide.as_ptr());
    let (page, length) = (core.clone(), wide.len() - 1);
    send(core, "Runtime.evaluate", text, move |answer| {
        overwrite(&page, length);
        let answer = answer.and_then(value_of);
        let answer = answer.as_ref().and_then(Value::as_str);
        if let Some(sites) = answer.and_then(|it| it.strip_prefix("elsewhere ")) {
            return done(Filled::Elsewhere(sites.to_owned()));
        }
        done(match answer {
            Some("readable") => Filled::Readable,
            Some("password") => Filled::Password,
            Some("name") => Filled::Name,
            Some("moved") => Filled::Moved,
            _ => Filled::Nothing,
        });
    });
    // The engine has taken its copy.
    wipe(&mut wide);
}

/// The engine passes the script on in pieces of memory that only it knows, and does not clear
/// them. New messages of the same length take their places. This is only as good as the
/// engine's habits: `bench vault` looks whether it still works.
fn overwrite(core: &ICoreWebView2, length: usize) {
    /// Its pipe to the page's process holds 128 KB before it starts again from the front.
    const PIPE: usize = 128 << 10;
    let (start, end) = (r#"{"silent":true,"expression":"0//"#, "\"}");
    let filling = length.saturating_sub(start.len() + end.len());
    let params = HSTRING::from(format!("{start}{}{end}", "-".repeat(filling)));
    for _ in 0..PIPE * 3 / 2 / length.max(1) {
        send(core, "Runtime.evaluate", PCWSTR(params.as_ptr()), |_| {});
    }
}

/// The script with the login, as parameters for the engine. Every text gets its whole room at
/// once, because growing would leave a copy of the password in memory.
fn fill_params(login: &Login) -> String {
    let script = include_str!("fill.js").trim_end();
    let texts = [&login.site, &login.name, &login.password, &login.agreed];
    // One character can become six, such as "\u0001".
    let room = script.len() + texts.iter().map(|it| it.len() * 6 + 3).sum::<usize>() + 2;
    let mut code = Vec::with_capacity(room);
    code.extend_from_slice(script.as_bytes());
    for (index, text) in texts.into_iter().enumerate() {
        code.push(if index == 0 { b'(' } else { b',' });
        serde_json::to_writer(&mut code, text).expect("text into memory");
    }
    code.push(b')');
    debug_assert!(code.len() <= room);
    let code = String::from_utf8(code).expect("made of texts");
    let mut params = Vec::with_capacity(code.len() * 6 + 100);
    params.extend_from_slice(br#"{"returnByValue":true,"silent":true,"expression":"#);
    serde_json::to_writer(&mut params, &code).expect("text into memory");
    params.push(b'}');
    wipe(&mut code.into_bytes());
    String::from_utf8(params).expect("made of texts")
}

pub fn read_scroll(core: &ICoreWebView2, done: impl FnOnce(String, (i32, i32)) + 'static) {
    evaluate(core, SCROLL, |answer| {
        let read = || -> Option<_> {
            let answer = answer?;
            let number = |index: usize| i32::try_from(answer.get(index)?.as_i64()?).ok();
            let url = answer.get(0)?.as_str()?.to_owned();
            Some((url, (number(1)?, number(2)?)))
        };
        if let Some((url, scroll)) = read() {
            done(url, scroll);
        }
    });
}

pub fn restore_scroll(core: &ICoreWebView2, (x, y): (i32, i32)) {
    evaluate(core, &format!("{SCROLL_TO}({x}, {y})"), |_| {});
}

/// The engine's back/forward list: entry numbers and addresses, and the position.
pub fn read_history(core: &ICoreWebView2, done: impl FnOnce(Vec<(i64, String)>, usize) + 'static) {
    devtools(core, "Page.getNavigationHistory", json!({}), |answer| {
        if let Some((entries, at)) = answer.as_ref().and_then(parse_history) {
            done(entries, at);
        }
    });
}

fn parse_history(answer: &Value) -> Option<(Vec<(i64, String)>, usize)> {
    let entries = answer.get("entries")?.as_array()?.iter().map(|entry| {
        let url = entry.get("url")?.as_str()?.to_owned();
        Some((entry.get("id")?.as_i64()?, url))
    });
    let at = usize::try_from(answer.get("currentIndex")?.as_i64()?).ok()?;
    Some((entries.collect::<Option<_>>()?, at))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_few_words_are_looked_for() {
        assert_eq!(few_words("  Käse 🧀 \n").as_deref(), Some("  Käse 🧀 \n"));
        assert!(few_words(&"é".repeat(100)).is_some());
        for not in ["", " \n ", "one\ntwo", "a\tb", &"é".repeat(101)] {
            assert_eq!(few_words(not), None, "{not:?}");
        }
    }

    #[test]
    fn history_is_read_from_the_engines_answer() {
        let answer = json!({
            "currentIndex": 1,
            "entries": [
                { "id": 5, "url": "http://a/", "title": "" },
                { "id": 6, "url": "http://b/", "title": "" },
            ],
        });
        let expected = vec![(5, "http://a/".into()), (6, "http://b/".into())];
        assert_eq!(parse_history(&answer), Some((expected, 1)));
        assert_eq!(parse_history(&json!({ "entries": [] })), None);
    }

    #[test]
    fn a_script_error_is_not_an_answer() {
        let good = json!({ "result": { "type": "boolean", "value": false } });
        assert_eq!(value_of(good), Some(json!(false)));
        let bad = json!({ "result": { "value": {} }, "exceptionDetails": {} });
        assert_eq!(value_of(bad), None);
    }

    #[test]
    fn one_silent_frame_makes_the_page_unclear() {
        for silent in [false, true] {
            let result = Rc::new(RefCell::new(None));
            let seen = result.clone();
            let asking = Rc::new(RefCell::new(Asking {
                left: 2,
                result: Some(PageCheck::default()),
                done: Some(Box::new(move |check| *seen.borrow_mut() = Some(check))),
            }));
            Asking::answer(&asking, |_| (!silent).then_some(()));
            assert_eq!(*result.borrow(), None);
            Asking::answer(&asking, |check| {
                check.unsaved = true;
                Some(())
            });
            let clear = result.borrow().unwrap().map(|check| check.unsaved);
            assert_eq!(clear, (!silent).then_some(true));
        }
    }
}
