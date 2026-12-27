//! Checks which edits keep a page loaded, with real key presses in the real app.

use anyhow::Result;

use crate::{
    Dash,
    keep::Log,
    leave::{Checks, print},
};

struct Case {
    name: &'static str,
    /// What the page contains.
    body: &'static str,
    keys: &'static [&'static str],
    unloads: bool,
}

const HI: &[&str] = &["h", "i"];
const HI_CLEARED: &[&str] = &["h", "i", "Backspace", "Backspace"];
const HI_SENT: &[&str] = &["h", "i", "Enter"];

const CASES: &[Case] = &[
    Case {
        name: "text in a form",
        body: "<input id=f>",
        keys: HI,
        unloads: false,
    },
    Case {
        name: "text typed and deleted again",
        body: "<input id=f>",
        keys: HI_CLEARED,
        unloads: true,
    },
    Case {
        name: "field back to its original value",
        body: "<input id=f value=name>",
        keys: HI_CLEARED,
        unloads: true,
    },
    Case {
        name: "field with a changed value",
        body: "<input id=f value=name>",
        keys: HI,
        unloads: false,
    },
    Case {
        name: "search box by type",
        body: "<input id=f type=search>",
        keys: HI,
        unloads: true,
    },
    Case {
        name: "search box by role",
        body: "<form role=search><textarea id=f></textarea></form>",
        keys: HI,
        unloads: true,
    },
    Case {
        name: "search box by name, on a page that listens for leaving",
        body: "<input id=f name=q><script>addEventListener('beforeunload', () => {})</script>",
        keys: HI,
        unloads: true,
    },
    Case {
        name: "large text named q is not a search box",
        body: "<textarea id=f name=q></textarea>",
        keys: HI,
        unloads: false,
    },
    Case {
        name: "chat message that was sent",
        body: "<textarea id=f onkeydown=\"if (event.key == 'Enter') { \
               event.preventDefault(); this.value = '' }\"></textarea>",
        keys: HI_SENT,
        unloads: true,
    },
    Case {
        name: "editor that empties its hidden field",
        body: "<textarea id=f oninput=\"window.text = this.value; this.value = ''\"></textarea>",
        keys: HI,
        unloads: false,
    },
    Case {
        name: "editor that takes the keys itself",
        body: "<div id=f contenteditable onkeydown=\"window.text = event.key; \
               event.preventDefault()\"></div>",
        keys: HI,
        unloads: false,
    },
    Case {
        name: "rich text",
        body: "<div id=f contenteditable></div>",
        keys: HI,
        unloads: false,
    },
    Case {
        name: "rich text deleted again",
        body: "<div id=f contenteditable></div>",
        keys: HI_CLEARED,
        unloads: true,
    },
    Case {
        name: "rich chat that draws its own text, sent",
        body: "<div id=f contenteditable onkeydown=\"event.preventDefault(); \
               this.textContent = event.key == 'Enter' ? '' : this.textContent + event.key\">\
               </div>",
        keys: HI_SENT,
        unloads: true,
    },
    Case {
        name: "field that disappeared with its text",
        body: "<input id=f onkeyup=\"if (this.value == 'hi') this.remove()\">",
        keys: HI,
        unloads: false,
    },
    Case {
        name: "field in a shadow root",
        body: "<div id=host></div><script>const f = document.createElement('input'); \
               host.attachShadow({ mode: 'closed' }).append(f)</script>",
        keys: HI,
        unloads: false,
    },
    Case {
        name: "field in a frame",
        body: "<iframe srcdoc=\"<input id=f>\"></iframe>\
               <script>onload = () => { frames[0].focus(); frames[0].f.focus() }</script>",
        keys: HI,
        unloads: false,
    },
    Case {
        name: "page that replaced its document",
        body: "<script>onload = () => { document.open(); \
               document.write('<input id=f>'); document.close(); f.focus() }</script>",
        keys: HI,
        unloads: false,
    },
    Case {
        name: "page that asks before leaving, nothing typed",
        body: "<button id=f>x</button><script>\
               addEventListener('beforeunload', event => event.preventDefault())</script>",
        keys: HI,
        unloads: false,
    },
    Case {
        name: "page that was only touched",
        body: "<button id=f>x</button>",
        keys: HI,
        unloads: true,
    },
];

/// The page for one case, which puts the cursor into its field.
pub fn page(number: &str) -> String {
    let case = number
        .parse()
        .ok()
        .and_then(|number: usize| CASES.get(number));
    let body = case.map_or("", |case| case.body);
    format!(
        "<!doctype html><title>edit</title><body>{body}<script>\
         if (typeof f !== 'undefined') f.focus()</script>"
    )
}

pub fn run(port: u16) -> Result<()> {
    let first = format!("http://127.0.0.1:{port}/untouched");
    let mut dash = Dash::start(&["--tab", &first])?;
    let mut log = Log::default();
    log.wait(&dash, "loaded 1")?;
    for (number, case) in CASES.iter().enumerate() {
        let tab = number + 2;
        dash.tell(&format!("open http://127.0.0.1:{port}/edit/{number}"))?;
        log.wait(&dash, &format!("loaded {tab}"))?;
        log.quiet(&dash, 400);
        for key in case.keys {
            dash.tell(&format!("press {key}"))?;
            log.quiet(&dash, 60);
        }
        log.quiet(&dash, 200);
    }
    dash.tell("select 1")?;
    for tab in 2..CASES.len() + 2 {
        dash.tell(&format!("sleep-anyway {tab}"))?;
    }
    log.quiet(&dash, 10_000);
    let checks: Checks = CASES
        .iter()
        .enumerate()
        .map(|(number, case)| {
            let wanted = if case.unloads {
                "unloaded"
            } else {
                "suspended"
            };
            (case.name, log.depth(number + 2), wanted)
        })
        .collect();
    print(checks)
}
