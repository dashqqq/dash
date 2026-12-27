//! Estimates how much memory and processor time each page uses.
//!
//! Pages of one site can share a process, and one page can use several. Each
//! process is split evenly between the pages it shows. The browser, graphics and
//! network processes belong to no page, so they are counted apart.

use std::{
    collections::{BTreeMap, HashMap, HashSet},
    mem::size_of,
    time::{Duration, Instant},
};

use webview2_com::Microsoft::Web::WebView2::Win32::*;
use windows::{
    Win32::{
        Foundation::FILETIME,
        System::{
            ProcessStatus::{
                GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX2,
            },
            Threading::{GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION},
        },
    },
    core::{BOOL, Interface, Owned, Result},
};

use super::{graphics, read_string};
use crate::{Part, Usage, ViewId};

/// Windows counts processor time in steps of 16 ms. Over a few milliseconds, one step looks like
/// a third of the PC. So a measurement that comes sooner has no figure for the processor.
const SHORTEST: Duration = Duration::from_secs(1);

/// The processor time of each process at the last measurement.
#[derive(Default)]
pub struct Before {
    at: Option<Instant>,
    /// By process id and creation time, because ids are reused.
    times: HashMap<(u32, u64), u64>,
}

pub struct Measured {
    pub pages: Vec<(ViewId, Usage)>,
    pub parts: Vec<(Part, Usage)>,
    /// Developer tools are open for at least one page.
    pub devtools: bool,
    /// Whether the graphics card draws pages.
    pub card: Option<bool>,
}

#[derive(Clone, Copy, Default)]
struct Sum {
    bytes: u64,
    /// In units of 100 ns.
    time: u64,
}

impl Sum {
    fn add(&mut self, other: Sum, share: u64) {
        self.bytes += other.bytes / share;
        self.time += other.time / share;
    }

    /// `span` is the time since the last measurement on all processors together.
    fn usage(self, span: Option<u64>) -> Usage {
        Usage {
            mb: u32::try_from(self.bytes >> 20).unwrap_or(u32::MAX),
            cpu: span.map(|span| (self.time as f64 * 100. / span.max(1) as f64).min(100.) as f32),
        }
    }
}

pub fn estimate(
    // None before the first page.
    processes: Option<&ICoreWebView2ProcessExtendedInfoCollection>,
    main_frames: &HashMap<u32, ViewId>,
    before: &mut Before,
) -> Result<Measured> {
    let now = Instant::now();
    let processors = std::thread::available_parallelism().map_or(1, |count| count.get() as u64);
    let since = before.at.map(|at| now - at);
    let is_soon = since.is_some_and(|since| since < SHORTEST);
    let span = since
        .filter(|_| !is_soon)
        .map(|since| since.as_nanos() as u64 / 100 * processors);
    let old = &before.times;
    let mut times = HashMap::new();

    let mut pages: HashMap<ViewId, Sum> = HashMap::new();
    let mut parts: BTreeMap<Part, Sum> = BTreeMap::new();
    let mut devtools = false;
    let mut card = None;
    let mut used = |pid: u32| {
        let (bytes, created, time) = read(pid)?;
        let key = (pid, created);
        times.insert(key, time);
        Some(Sum {
            bytes,
            // All of it for a process that is new.
            time: time.saturating_sub(old.get(&key).copied().unwrap_or_default()),
        })
    };
    if let Some(own) = used(std::process::id()) {
        parts.insert(Part::Dash, own);
    }
    let mut count = 0;
    if let Some(processes) = processes {
        // SAFETY: A valid out pointer, and live objects on their own thread.
        unsafe { processes.Count(&mut count) }?;
    }
    for index in 0..count {
        let Some(processes) = processes else { break };
        // SAFETY: The index is in range. The out pointers are valid.
        let (process, info, pid) = unsafe {
            let process = processes.GetValueAtIndex(index)?;
            let info = process.ProcessInfo()?;
            let mut pid = 0;
            info.ProcessId(&mut pid)?;
            (process, info, pid)
        };
        let mut kind = COREWEBVIEW2_PROCESS_KIND::default();
        // SAFETY: As above.
        unsafe { info.Kind(&mut kind) }?;
        let Some(used) = used(pid as u32) else {
            continue;
        };
        if kind == COREWEBVIEW2_PROCESS_KIND_GPU {
            card = graphics::uses_card(pid as u32);
        }
        let part = match kind {
            COREWEBVIEW2_PROCESS_KIND_RENDERER => Part::Hidden,
            COREWEBVIEW2_PROCESS_KIND_BROWSER => Part::Engine,
            COREWEBVIEW2_PROCESS_KIND_GPU => Part::Graphics,
            _ => Part::Helpers,
        };
        if part != Part::Hidden {
            parts.entry(part).or_default().add(used, 1);
            continue;
        }
        let mut shown = HashSet::new();
        // SAFETY: As above.
        let frames = unsafe { process.AssociatedFrameInfos()?.GetIterator() }?;
        let mut more = BOOL(0);
        // SAFETY: As above.
        unsafe { frames.HasCurrent(&mut more) }?;
        while more.as_bool() {
            // SAFETY: There is a current item.
            let frame = unsafe { frames.GetCurrent() }?;
            // SAFETY: `read_string` passes a valid out pointer.
            let source = read_string(|out| unsafe { frame.Source(out) })?;
            devtools |= source.starts_with("devtools://");
            shown.insert(top_frame(frame.cast()?)?);
            // SAFETY: As above.
            unsafe { frames.MoveNext(&mut more) }?;
        }
        let share = shown.len().max(1) as u64;
        for frame in &shown {
            match main_frames.get(frame) {
                Some(id) => pages.entry(*id).or_default().add(used, share),
                None => parts.entry(part).or_default().add(used, share),
            }
        }
        if shown.is_empty() {
            parts.entry(part).or_default().add(used, 1);
        }
    }
    if !is_soon {
        *before = Before {
            at: Some(now),
            times,
        };
    }
    let pages = pages.into_iter().map(|(id, sum)| (id, sum.usage(span)));
    let parts = parts.into_iter().map(|(part, sum)| (part, sum.usage(span)));
    Ok(Measured {
        pages: pages.collect(),
        parts: parts.collect(),
        devtools,
        card,
    })
}

fn top_frame(mut frame: ICoreWebView2FrameInfo2) -> Result<u32> {
    // SAFETY: Live objects on their own thread. A main frame has no parent.
    unsafe {
        while let Ok(parent) = frame.ParentFrameInfo() {
            frame = parent.cast()?;
        }
        let mut id = 0;
        frame.FrameId(&mut id)?;
        Ok(id)
    }
}

/// Private memory in RAM, the creation time and the processor time used so far, or
/// `None` if the process has just ended.
fn read(pid: u32) -> Option<(u64, u64, u64)> {
    let ticks =
        |time: FILETIME| (u64::from(time.dwHighDateTime) << 32) | u64::from(time.dwLowDateTime);
    let (mut created, mut exited, mut kernel, mut user) = Default::default();
    let mut counters = PROCESS_MEMORY_COUNTERS_EX2::default();
    let size = size_of::<PROCESS_MEMORY_COUNTERS_EX2>() as u32;
    // SAFETY: `Owned` closes the handle. Windows accepts the larger EX2 structure
    // when its size is given.
    unsafe {
        let process = Owned::new(OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?);
        GetProcessMemoryInfo(
            *process,
            (&raw mut counters).cast::<PROCESS_MEMORY_COUNTERS>(),
            size,
        )
        .ok()?;
        GetProcessTimes(*process, &mut created, &mut exited, &mut kernel, &mut user).ok()?;
    }
    let bytes = counters.PrivateWorkingSetSize as u64;
    Some((bytes, ticks(created), ticks(kernel) + ticks(user)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn this_process_can_be_read() {
        let (bytes, created, _) = read(std::process::id()).unwrap();
        assert!(bytes > 0 && created > 0);
        assert!(read(0).is_none());
    }

    #[test]
    fn processor_time_becomes_a_share_of_the_pc() {
        let sum = Sum {
            bytes: 3 << 20,
            time: 50,
        };
        assert_eq!(
            sum.usage(Some(200)),
            Usage {
                mb: 3,
                cpu: Some(25.)
            }
        );
        assert_eq!(sum.usage(None).cpu, None);
        assert_eq!(sum.usage(Some(0)).cpu, Some(100.));
    }
}
