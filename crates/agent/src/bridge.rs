//! `dash --agent-bridge`: speaks the Model Context Protocol with the agent that started it,
//! as one line of JSON per message on standard input and output.

use std::{
    io::{BufRead, Write},
    path::Path,
    sync::mpsc,
};

use anyhow::{Context, Result};
use serde_json::{Value, json};

use crate::{
    Answer, Session,
    pipe::Client,
    tools::{INSTRUCTIONS, definitions},
};

/// The versions whose messages for tools are the ones used here. The newest comes first.
const VERSIONS: [&str; 4] = ["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];

const NO_WINDOW: &str = "The agent window is not open. Only the user can open it: in dash, \
                         with \"Agent mode\" in the menu, after turning it on in the settings \
                         under \"Experimental\". Ask them to, and try again.";
const LOST: &str = "The agent window was closed.";

/// Runs until the agent closes standard input.
pub fn run(folder: &Path) -> Result<()> {
    let (sender, lines) = mpsc::channel();
    std::thread::Builder::new()
        .name("agent input".into())
        .spawn(move || {
            for line in std::io::stdin().lock().lines().map_while(Result::ok) {
                if sender.send(line).is_err() {
                    return;
                }
            }
            // Also while a call waits for the user: nobody would hear the answer.
            std::process::exit(0);
        })
        .context("no thread for the input")?;
    let mut window = None;
    for line in lines {
        let answer = match serde_json::from_str(&line) {
            Ok(message) => reply(&message, |name, given| {
                call(folder, &mut window, name, given)
            }),
            Err(_) => Some(problem(&Value::Null, -32700, "This is not JSON.")),
        };
        if let Some(answer) = answer {
            let mut out = std::io::stdout().lock();
            writeln!(out, "{answer}")?;
            out.flush()?;
        }
    }
    Ok(())
}

fn call(folder: &Path, window: &mut Option<Client>, name: &str, given: &Value) -> Answer {
    // The last window may have been closed, and another one opened.
    for _ in 0..2 {
        let fresh = window.is_none();
        if fresh {
            *window = Session::find(folder)
                .and_then(|session| Client::connect(&session))
                .ok();
        }
        let Some(client) = window else {
            return Answer::failed(NO_WINDOW);
        };
        match client.call(name, given) {
            Ok(answer) => return answer,
            Err(_) => *window = None,
        }
        if fresh {
            break;
        }
    }
    Answer::failed(LOST)
}

fn problem(id: &Value, code: i32, text: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": text } })
}

/// `None` for messages that expect no answer.
fn reply(message: &Value, call: impl FnOnce(&str, &Value) -> Answer) -> Option<Value> {
    let id = message.get("id")?;
    let method = message.get("method")?.as_str()?;
    let given = message.get("params").unwrap_or(&Value::Null);
    let result = match method {
        "initialize" => {
            let asked = given["protocolVersion"].as_str().unwrap_or_default();
            let version = VERSIONS.iter().find(|&&version| version == asked);
            json!({
                "protocolVersion": version.unwrap_or(&VERSIONS[0]),
                "capabilities": { "tools": {} },
                "serverInfo": { "name": "dash", "version": env!("CARGO_PKG_VERSION") },
                "instructions": INSTRUCTIONS,
            })
        }
        "ping" => json!({}),
        "tools/list" => json!({ "tools": definitions() }),
        "tools/call" => {
            let Some(name) = given["name"].as_str() else {
                return Some(problem(id, -32602, "The tool has no name."));
            };
            let answer = call(name, &given["arguments"]);
            let mut content = vec![json!({ "type": "text", "text": answer.text })];
            if let Some(picture) = answer.picture {
                let picture = json!({ "type": "image", "data": picture, "mimeType": "image/jpeg" });
                content.push(picture);
            }
            json!({ "content": content, "isError": answer.failed })
        }
        _ => return Some(problem(id, -32601, "There is no such method.")),
    };
    Some(json!({ "jsonrpc": "2.0", "id": id, "result": result }))
}

/// For the fuzzer, see `fuzz/README.md`. Not in any normal build.
#[cfg(fuzzing)]
pub fn fuzz(message: &Value) -> Option<Value> {
    reply(message, |name, given| {
        match crate::Tool::read(name, given) {
            Ok(_) => Answer::said("done"),
            Err(why) => Answer::failed(why),
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ask(message: Value) -> Option<Value> {
        reply(&message, |name, given| {
            Answer::said(format!("{name} {given}"))
        })
    }

    #[test]
    fn the_protocol_is_spoken() {
        let hello = |version: &str| {
            let given = json!({ "protocolVersion": version });
            let answer = ask(json!({ "id": 1, "method": "initialize", "params": given }));
            answer.unwrap()["result"]["protocolVersion"].clone()
        };
        assert_eq!(hello("2025-03-26"), "2025-03-26");
        assert_eq!(hello("2999-01-01"), VERSIONS[0]);
        assert_eq!(ask(json!({ "method": "notifications/initialized" })), None);

        let given = json!({ "name": "find", "arguments": { "text": "a" } });
        let answer = ask(json!({ "id": "x", "method": "tools/call", "params": given })).unwrap();
        assert_eq!(answer["id"], "x");
        assert_eq!(answer["result"]["isError"], false);
        assert_eq!(
            answer["result"]["content"][0]["text"],
            "find {\"text\":\"a\"}"
        );
        let answer = ask(json!({ "id": 2, "method": "resources/list" })).unwrap();
        assert_eq!(answer["error"]["code"], -32601);
    }

    #[test]
    fn without_a_window_it_says_who_can_open_one() {
        let answer = call(Path::new("no-such-folder"), &mut None, "read", &Value::Null);
        assert!(answer.failed && answer.text.contains("Only the user"));
    }
}
