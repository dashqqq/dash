//! Smart Speed: downloads one file over as many connections as really help.
//!
//! It begins at once with one connection. While the file comes, it tries more, and keeps
//! them only if the whole becomes clearly faster. dash's own design:
//!
//! - `plan` knows which bytes are there and who fetches which.
//! - `tune` decides how many connections there should be. It sees only numbers, no network.
//! - `journal` remembers what is safely on the disk, so that a power cut costs seconds.
//! - `http` is one request, with the certificates and the proxy of Windows.
//! - `why` says in one sentence what holds a download back.
//! - `job` puts them together.
//!
//! Nothing here goes around a limit of a site: "slow down" is obeyed, and there are no
//! proxies, false names or sign-ins of others.

mod http;
mod job;
mod journal;
mod plan;
mod tune;
mod why;

pub use http::{Answer, Ask, No, Protocol, get, referrer};
pub use job::{Cookies, Ending, Job, Order, PartNow, Status, start};
pub use journal::{Disk, Journal, Store, kept};
pub use tune::MOST;
pub use why::Why;

/// Which version of a file this is. Parts of two versions are never put together.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Version {
    /// A strong ETag, or else the time of the last change, as the server wrote it.
    pub mark: String,
    pub size: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Trouble {
    /// No connection for a long time. It can go on later.
    Network,
    /// The certificate is not good. Never ignored.
    Certificate,
    /// The server does not give the file any more, with this answer. A link that has run out
    /// looks like this too.
    Refused(u32),
    /// The server has another version of the file than the part that is here.
    Changed,
    /// It asks to wait for longer than makes sense here, in seconds.
    Busy(u64),
    /// Nothing that dash should fetch by itself, for example a page instead of a file.
    NotOurs,
    DiskFull,
    /// The file could not be written.
    File,
}

impl Trouble {
    /// Whether what is there can be continued later.
    pub fn can_resume(&self) -> bool {
        !matches!(self, Self::Changed | Self::NotOurs)
    }
}

/// For the fuzzer, see `fuzz/README.md`. Not in any normal build.
#[cfg(fuzzing)]
pub fn fuzz(data: &[u8]) {
    journal::fuzz(data);
    if let Ok(text) = std::str::from_utf8(data) {
        http::fuzz(text);
    }
}
