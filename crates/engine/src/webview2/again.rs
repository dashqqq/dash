//! Shows the last seconds of a video again, and pauses or plays it, while another program is in
//! front. The same way as in `glow.rs`: fixed commands in a world of its own, no click pretended.

use serde_json::{Value, json};
use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2;

use super::{check::devtools, glow};
use crate::{Again, AgainCommand, AgainTrouble};

const BINDING: &str = "dashAgainSays";

/// `done` gets why it did not work, if so.
pub fn command(
    core: &ICoreWebView2,
    command: AgainCommand,
    done: impl FnOnce(Option<AgainTrouble>) + 'static,
) {
    let call = match command {
        AgainCommand::Arm => "arm()",
        AgainCommand::Again => "again()",
        AgainCommand::Toggle => "toggle()",
        AgainCommand::Stop => "stop()",
    };
    run(core, command == AgainCommand::Arm, call, move |answer| {
        done(match answer {
            Some(Value::Null) => None,
            Some(Value::String(why)) => Some(trouble(&why)),
            _ => Some(AgainTrouble::Gone),
        });
    });
}

/// How the video stands. For tests.
pub fn state(core: &ICoreWebView2, done: impl FnOnce(String) + 'static) {
    run(core, true, "state()", move |answer| {
        done(answer.map_or_else(|| "nothing".into(), |it| it.to_string()));
    });
}

fn run(
    core: &ICoreWebView2,
    is_first: bool,
    call: &'static str,
    done: impl FnOnce(Option<Value>) + 'static,
) {
    let page = core.clone();
    glow::isolated(core, glow::WORLD, move |world| {
        let Some(world) = world else {
            return done(None);
        };
        if !is_first {
            // A new document has no such object, and then nothing happens in it.
            let script = format!("globalThis.dashAgain ? dashAgain.{call} : 'gone'");
            return glow::run(&page, world, &script, done);
        }
        let binding = json!({ "name": BINDING, "executionContextId": world });
        let page_too = page.clone();
        devtools(&page, "Runtime.addBinding", binding, move |added| {
            if added.is_none() {
                return done(None);
            }
            let script = include_str!("again.js").replace("BINDING", BINDING);
            glow::run(&page_too, world, &format!("{script}.{call}"), done);
        });
    });
}

fn trouble(why: &str) -> AgainTrouble {
    match why {
        "ad" => AgainTrouble::Ad,
        "loading" => AgainTrouble::Loading,
        "start" => AgainTrouble::Start,
        "none" => AgainTrouble::None,
        "several" => AgainTrouble::Several,
        "protected" => AgainTrouble::Protected,
        "live" | "unseekable" => AgainTrouble::Live,
        _ => AgainTrouble::Gone,
    }
}

/// What the script tells by itself. Only its world has the function, and the page not.
pub fn called(event: &Value) -> Option<Again> {
    if event.get("name")? != BINDING {
        return None;
    }
    let told: Value = serde_json::from_str(event.get("payload")?.as_str()?).ok()?;
    let number = |name: &str| told[name].as_f64().filter(|it| it.is_finite());
    match told["what"].as_str()? {
        "shown" => Some(Again::Shown {
            from: number("from")?,
            to: number("to")?,
            over: number("over")?,
        }),
        "denied" => Some(Again::Denied),
        "gone" => Some(Again::Gone),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_the_script_says_is_understood() {
        let event = |name: &str, payload: &str| json!({ "name": name, "payload": payload });
        let shown = r#"{"what":"shown","from":1.5,"to":11.5,"over":0.02}"#;
        assert_eq!(
            called(&event(BINDING, shown)),
            Some(Again::Shown {
                from: 1.5,
                to: 11.5,
                over: 0.02
            })
        );
        let gone = r#"{"what":"gone","why":"another film"}"#;
        assert_eq!(called(&event(BINDING, gone)), Some(Again::Gone));
        assert_eq!(called(&event("dashVideo", gone)), None);
        for bad in [
            "",
            "{}",
            "[]",
            r#"{"what":"shown","from":"1"}"#,
            r#"{"what":7}"#,
        ] {
            assert_eq!(called(&event(BINDING, bad)), None, "{bad}");
        }
    }
}
