//! Saves videos that a page plays, if they are neither protected nor on a site that forbids it.
//!
//! - `list` reads the lists of a stream, HLS or DASH, and refuses everything encrypted or live.
//! - `save` fetches the pieces, checks and counts them, and goes on after a pause or a crash.
//! - `ts` and `mp4` take pieces apart, in safe Rust.
//! - `join` writes the film with the media tools of Windows. dash runs it in a process of its
//!   own with few rights, because it is the only part that is not written in Rust.
//!
//! dash's own code. Nothing here undoes any protection: what is encrypted is refused.

pub mod apart;
mod frames;
pub mod join;
mod list;
mod mp4;
pub mod save;
mod ts;

pub use frames::Fault;

/// Why a video cannot be saved, or not now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Trouble {
    /// The user stopped it.
    Stopped,
    Web(speed::Trouble),
    /// It is encrypted.
    Protected,
    /// A broadcast that still goes on.
    Live,
    /// A kind that dash cannot put together.
    Unknown,
    /// It makes no sense.
    Broken,
    /// This Windows has no media tools.
    NoTools,
    DiskFull,
    File,
}

impl From<std::io::Error> for Trouble {
    fn from(error: std::io::Error) -> Self {
        Fault::from(error).into()
    }
}

impl From<Fault> for Trouble {
    fn from(fault: Fault) -> Self {
        match fault {
            Fault::Protected => Self::Protected,
            Fault::Unknown | Fault::Mixed => Self::Unknown,
            Fault::Broken => Self::Broken,
            Fault::NoTools => Self::NoTools,
            Fault::DiskFull => Self::DiskFull,
            Fault::File => Self::File,
        }
    }
}

/// For the fuzzer, see `fuzz/README.md`. Not in any normal build.
#[cfg(fuzzing)]
pub fn fuzz_list(text: &str) {
    list::fuzz(text);
}

/// Reads every frame of a file.
#[cfg(fuzzing)]
pub fn fuzz_track(path: &std::path::Path) {
    use frames::Source;
    fn all(mut source: impl Source) {
        let mut left = 100_000;
        while left > 0 && matches!(source.next(), Ok(Some(_))) {
            left -= 1;
        }
    }
    for picture in [true, false] {
        if let Ok(Some(it)) = ts::Stream::open(path, picture) {
            all(it);
        }
        if let Ok(Some(it)) = mp4::Fragments::open(path, picture) {
            all(it);
        }
    }
    if let Ok(it) = ts::Bare::open(path) {
        all(it);
    }
}
