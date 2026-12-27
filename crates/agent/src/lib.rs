//! The way from an agent, such as Claude Code, to dash's agent window.
//!
//! The agent starts `dash --agent-bridge`, which speaks the Model Context Protocol over
//! standard input and output. That passes each call through a named pipe to the window that
//! the user has opened. Only programs of this Windows user can open the pipe, and only with a
//! secret that is new for every window. There is no network port.
//!
//! The second start of dash speaks to the first one in the same way. See `door.rs`.
//!
//! This crate knows nothing about pages, and decides nothing.

mod bridge;
mod door;
mod pipe;
mod session;
mod tools;

pub use bridge::run as bridge;
pub use door::{Knock, keep_door, knock};
pub use pipe::{Event, serve};
pub use session::Session;
pub use tools::{Answer, Tabs, Tool};

/// For the fuzzer, see `fuzz/README.md`. Not in any normal build.
#[cfg(fuzzing)]
pub fn fuzz(text: &str) {
    let Ok(value) = serde_json::from_str::<serde_json::Value>(text) else {
        return;
    };
    let _ = Tool::from_call(&value);
    let _ = Answer::from_json(&value);
    let _ = bridge::fuzz(&value);
}
