//! What an agent does with a page: look, find, click, type, scroll. Everything goes through
//! developer-tools commands inside this process. There is no port that another program could use.
//!
//! The script lives in an isolated world, so that a page cannot change what it reports.
//! Whether something may be done is not decided here.

use serde_json::{Value, json};
use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2;

use super::{
    check::{self, devtools},
    glow,
};
use crate::{AgentAsk, AgentSays, Enter, Item, Target};

const WORLD: &str = "dash-agent";
/// What a page can make dash hold, at most.
const LONGEST: usize = 64 << 20;

pub fn ask(core: &ICoreWebView2, ask: AgentAsk, done: impl FnOnce(AgentSays) + 'static) {
    let text = |text: &str| Value::from(text).to_string();
    match ask {
        AgentAsk::Read => {
            let script = include_str!("article.js")
                .replace("SELECTED", "false")
                .replace("CAREFUL", "true");
            run(core, script, |tree| {
                let tree = tree.and_then(|tree| tree.as_str().map(str::to_owned));
                done(AgentSays::Tree(tree.filter(|tree| tree.len() <= LONGEST)));
            });
        }
        AgentAsk::Find(words) => {
            call(core, format!("find({})", text(&words)), |found| {
                done(found.as_ref().and_then(items).unwrap_or(AgentSays::Nothing));
            });
        }
        AgentAsk::Target(number) => call(core, format!("target({number})"), |found| {
            let target = found.as_ref().and_then(target).map(Box::new);
            done(target.map_or(AgentSays::Nothing, AgentSays::Target));
        }),
        AgentAsk::Enter => call(core, "enter()".into(), |found| {
            let enter = found.as_ref().and_then(enter).map(Box::new);
            done(enter.map_or(AgentSays::Nothing, AgentSays::Enter));
        }),
        AgentAsk::Focus(number) => {
            call(core, format!("focus({number})"), |ok| done(yes(ok)));
        }
        AgentAsk::Choose(number, words) => {
            let script = format!("choose({number}, {})", text(&words));
            call(core, script, |ok| done(yes(ok)));
        }
        AgentAsk::Has(words) => {
            call(core, format!("has({})", text(&words)), |ok| done(yes(ok)));
        }
        AgentAsk::Held(number) => call(core, format!("held({number})"), |held| {
            let held = held.and_then(|held| held.as_str().map(str::to_owned));
            done(held.map_or(AgentSays::Nothing, AgentSays::Held));
        }),
        AgentAsk::Scroll(part) => call(core, format!("scroll({part})"), |at| {
            let read = || {
                let number = |index: usize| at.as_ref()?.get(index)?.as_f64();
                Some(AgentSays::Scrolled {
                    top: number(0)?,
                    view: number(1)?,
                    height: number(2)?,
                })
            };
            done(read().unwrap_or(AgentSays::Nothing));
        }),
        AgentAsk::Picture => {
            let how = json!({ "format": "jpeg", "quality": 80, "optimizeForSpeed": true });
            devtools(core, "Page.captureScreenshot", how, |answer| {
                let data = answer.and_then(|answer| Some(answer.get("data")?.as_str()?.to_owned()));
                done(data.map_or(AgentSays::Nothing, AgentSays::Picture));
            });
        }
        AgentAsk::Mark(place) => {
            mark(core, place);
            done(AgentSays::Done(true));
        }
    }
}

/// Draws a frame around a place, above the page. The page can neither see nor draw it.
fn mark(core: &ICoreWebView2, place: Option<[f64; 4]>) {
    let Some([x, y, width, height]) = place else {
        devtools(core, "Overlay.hideHighlight", json!({}), |_| {});
        return;
    };
    let (margin, round) = (4., |length: f64| length.round() as i64);
    let area = json!({
        "x": round(x - margin), "y": round(y - margin),
        "width": round(width + margin * 2.), "height": round(height + margin * 2.),
        "color": { "r": 35, "g": 163, "b": 125, "a": 0.18 },
        "outlineColor": { "r": 35, "g": 163, "b": 125, "a": 1. },
    });
    let page = core.clone();
    devtools(core, "DOM.enable", json!({}), move |_| {
        let core = page.clone();
        devtools(&page, "Overlay.enable", json!({}), move |_| {
            devtools(&core, "Overlay.highlightRect", area, |_| {});
        });
    });
}

fn call(core: &ICoreWebView2, what: String, done: impl FnOnce(Option<Value>) + 'static) {
    let script = include_str!("agent.js").trim_end();
    run(core, format!("{script}\ndashAgent.{what}"), done);
}

fn run(core: &ICoreWebView2, script: String, done: impl FnOnce(Option<Value>) + 'static) {
    let page = core.clone();
    glow::isolated(core, WORLD, move |world| match world {
        Some(world) => glow::run(&page, world, &script, done),
        None => done(None),
    });
}

fn yes(answer: Option<Value>) -> AgentSays {
    AgentSays::Done(answer == Some(Value::Bool(true)))
}

fn string(value: &Value, name: &str) -> Option<String> {
    Some(value.get(name)?.as_str()?.to_owned())
}

fn flag(value: &Value, name: &str) -> Option<bool> {
    value.get(name)?.as_bool()
}

fn items(answer: &Value) -> Option<AgentSays> {
    let items = answer.get("found")?.as_array()?.iter().map(|item| {
        Some(Item {
            number: u32::try_from(item.get("number")?.as_u64()?).ok()?,
            kind: string(item, "kind")?,
            name: string(item, "name")?,
            value: string(item, "value")?,
            off: flag(item, "off")?,
            near: flag(item, "near")?,
        })
    });
    let items = items.collect::<Option<_>>()?;
    let more = answer.get("more")?.as_u64()?;
    Some(AgentSays::Items { items, more })
}

fn enter(answer: &Value) -> Option<Enter> {
    let fields = answer.get("fields")?.as_array()?.iter().map(|field| {
        let part = |index: usize| Some(field.get(index)?.as_str()?.to_owned());
        Some((part(0)?, part(1)?))
    });
    Some(Enter {
        url: string(answer, "url")?,
        name: string(answer, "name")?,
        kind: string(answer, "kind")?,
        secret: flag(answer, "secret")?,
        words: string(answer, "words")?,
        submit: flag(answer, "submit")?,
        download: flag(answer, "download")?,
        file: flag(answer, "file")?,
        frame: flag(answer, "frame")?,
        href: string(answer, "href")?,
        form: string(answer, "form")?,
        fields: fields.collect::<Option<_>>()?,
    })
}

fn target(answer: &Value) -> Option<Target> {
    let number = |name: &str| answer.get(name)?.as_f64();
    Some(Target {
        meaning: enter(answer)?,
        x: number("x")? as i32,
        y: number("y")? as i32,
        place: [
            number("left")?,
            number("top")?,
            number("width")?,
            number("height")?,
        ],
        text: flag(answer, "text")?,
        off: flag(answer, "off")?,
        free: flag(answer, "free")?,
        over: string(answer, "over")?,
    })
}

/// Turns the wheel, clicks or types like the user does.
pub fn click(core: &ICoreWebView2, x: i32, y: i32) {
    for kind in ["mouseMoved", "mousePressed", "mouseReleased"] {
        let button = if kind == "mouseMoved" { "none" } else { "left" };
        let event = json!({ "type": kind, "x": x, "y": y, "button": button, "clickCount": 1 });
        check::devtools(core, "Input.dispatchMouseEvent", event, |_| {});
    }
}
