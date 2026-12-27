//! Memory and CPU use of a process and everything it started.

use std::{collections::HashMap, mem::size_of, os::windows::io::AsRawHandle};

use anyhow::Result;
use windows::{
    Wdk::System::Threading::{NtQueryInformationProcess, ProcessCommandLineInformation},
    Win32::{
        Foundation::{CloseHandle, FILETIME, HANDLE, UNICODE_STRING},
        System::{
            Diagnostics::Debug::ReadProcessMemory,
            Diagnostics::ToolHelp::{
                CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
                TH32CS_SNAPPROCESS,
            },
            JobObjects::{AssignProcessToJobObject, CreateJobObjectW, TerminateJobObject},
            Memory::{
                MEM_COMMIT, MEMORY_BASIC_INFORMATION, PAGE_GUARD, PAGE_NOACCESS, VirtualQueryEx,
            },
            ProcessStatus::{
                GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX2,
            },
            SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX},
            Threading::{
                GR_GDIOBJECTS, GR_USEROBJECTS, GetGuiResources, GetProcessHandleCount,
                GetProcessTimes, OpenProcess, PROCESS_QUERY_INFORMATION,
                PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_VM_READ,
            },
        },
    },
    core::Owned,
};

/// A program and everything it starts, held by one handle, so that all of it can be
/// stopped in one moment.
pub struct Group(Owned<HANDLE>);

impl Group {
    /// Call right after starting it: only what it starts later belongs to the group.
    pub fn of(child: &std::process::Child) -> Result<Self> {
        // SAFETY: A new job without a name, owned by the returned value. The handle of the
        // child is valid while `child` is.
        unsafe {
            let job = Owned::new(CreateJobObjectW(None, None)?);
            AssignProcessToJobObject(*job, HANDLE(child.as_raw_handle()))?;
            Ok(Self(job))
        }
    }

    pub fn stop(self) -> Result<()> {
        // SAFETY: Ends only the processes of this job.
        Ok(unsafe { TerminateJobObject(*self.0, 1) }?)
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Usage {
    pub processes: usize,
    /// Private memory in RAM now.
    pub working_set: u64,
    /// All private memory, including what was moved to disk.
    pub committed: u64,
    /// The root process alone.
    pub root_working_set: u64,
    pub cpu_100ns: u64,
}

struct Entry {
    parent: u32,
    created: u64,
    threads: u32,
}

/// Adds up `root` and all its descendants. Processes that cannot be read make
/// this fail, since a silent gap would make the result look better than it is.
pub fn measure_tree(root: u32) -> Result<Usage> {
    let entries = snapshot()?;
    let mut usage = Usage::default();
    for pid in descendants(root, &entries) {
        let Some(process) = open(pid) else {
            // It may have ended since the snapshot. Otherwise this is an error.
            anyhow::ensure!(!snapshot()?.contains_key(&pid), "could not read {pid}");
            continue;
        };
        let memory = memory(&process)?;
        usage.processes += 1;
        usage.working_set += memory.PrivateWorkingSetSize as u64;
        usage.committed += memory.PrivateUsage as u64;
        usage.cpu_100ns += times(&process)?.1;
        if pid == root {
            usage.root_working_set = memory.PrivateWorkingSetSize as u64;
        }
    }
    Ok(usage)
}

/// `root` and everything it started, with creation times. Only for looking: ids
/// are reused, so this must never decide what to stop.
pub fn tree(root: u32) -> Result<Vec<(u32, u64)>> {
    let entries = snapshot()?;
    let created = |pid| entries.get(&pid).map_or(0, |entry| entry.created);
    let found = descendants(root, &entries).into_iter();
    Ok(found.map(|pid| (pid, created(pid))).collect())
}

/// Every process that there is.
pub fn all() -> Result<Vec<u32>> {
    Ok(snapshot()?.into_keys().collect())
}

/// CPU time used so far by `root` and each descendant, with creation times.
pub fn cpu_times(root: u32) -> Result<Vec<((u32, u64), u64)>> {
    let entries = snapshot()?;
    let found = descendants(root, &entries).into_iter();
    Ok(found
        .filter_map(|pid| {
            let (created, cpu) = times(&open(pid)?).ok()?;
            Some(((pid, created), cpu))
        })
        .collect())
}

/// How often this text is in the memory of one process, in both ways to write it.
pub fn in_memory(pid: u32, text: &str) -> Result<usize> {
    let access = PROCESS_QUERY_INFORMATION | PROCESS_VM_READ;
    // SAFETY: OpenProcess fails cleanly for missing or protected processes.
    let process = Process(unsafe { OpenProcess(access, false, pid) }?);
    let wide: Vec<u8> = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
    let finders = [text.as_bytes(), &wide].map(memchr::memmem::Finder::new);
    let (mut at, mut found, mut read) = (0usize, 0, 0);
    loop {
        let mut region = MEMORY_BASIC_INFORMATION::default();
        let size = size_of::<MEMORY_BASIC_INFORMATION>();
        // SAFETY: The handle is open, and the structure states its size. An address after
        // the last one gives 0.
        if unsafe { VirtualQueryEx(process.0, Some(at as *const _), &mut region, size) } == 0 {
            break;
        }
        let closed = region.Protect.contains(PAGE_GUARD) || region.Protect.contains(PAGE_NOACCESS);
        if region.State == MEM_COMMIT && !closed {
            let mut bytes = vec![0u8; region.RegionSize];
            let mut got = 0;
            // SAFETY: The buffer has room for as much as is asked for. It fails cleanly if
            // the memory is gone meanwhile.
            let _ = unsafe {
                ReadProcessMemory(
                    process.0,
                    region.BaseAddress,
                    bytes.as_mut_ptr().cast(),
                    bytes.len(),
                    Some(&mut got),
                )
            };
            read += got;
            for finder in &finders {
                found += finder.find_iter(&bytes[..got]).count();
            }
        }
        at = region.BaseAddress as usize + region.RegionSize;
    }
    anyhow::ensure!(read > 1 << 20, "could not read the memory of {pid}");
    Ok(found)
}

/// What one or more processes hold.
#[derive(Clone, Copy, Debug, Default)]
pub struct Held {
    pub processes: u64,
    /// Private memory in RAM, and all private memory, in bytes.
    pub ram: u64,
    pub committed: u64,
    pub handles: u64,
    pub gdi: u64,
    pub user: u64,
    pub threads: u64,
}

/// What `root` holds, and what everything it started holds.
pub fn held(root: u32) -> Result<(Held, Held)> {
    let entries = snapshot()?;
    let (mut own, mut others) = (Held::default(), Held::default());
    for pid in descendants(root, &entries) {
        // SAFETY: OpenProcess fails cleanly for missing or protected processes.
        let process = unsafe { OpenProcess(PROCESS_QUERY_INFORMATION, false, pid) };
        let Ok(process) = process.map(Process) else {
            anyhow::ensure!(!snapshot()?.contains_key(&pid), "could not read {pid}");
            continue;
        };
        let memory = memory(&process)?;
        let mut handles = 0;
        // SAFETY: The handle is open, and `handles` is a valid out pointer.
        let (gdi, user) = unsafe {
            GetProcessHandleCount(process.0, &mut handles)?;
            (
                GetGuiResources(process.0, GR_GDIOBJECTS),
                GetGuiResources(process.0, GR_USEROBJECTS),
            )
        };
        let sum = if pid == root { &mut own } else { &mut others };
        sum.processes += 1;
        sum.ram += memory.PrivateWorkingSetSize as u64;
        sum.committed += memory.PrivateUsage as u64;
        sum.handles += u64::from(handles);
        sum.gdi += u64::from(gdi);
        sum.user += u64::from(user);
        sum.threads += entries
            .get(&pid)
            .map_or(0, |entry| u64::from(entry.threads));
    }
    Ok((own, others))
}

/// What a process of dash or its engine does, from its command line.
pub fn kind(pid: u32, root: u32) -> &'static str {
    if pid == root {
        return "dash";
    }
    let line = open(pid).and_then(|process| command_line(&process));
    let line = line.unwrap_or_default();
    let kinds = [
        ("--type=renderer", "pages"),
        ("--type=gpu-process", "gpu"),
        ("network.mojom", "network"),
        ("--type=", "other"),
        ("msedgewebview2", "engine"),
    ];
    let found = kinds.iter().find(|(part, _)| line.contains(part));
    found.map_or("other", |(_, kind)| kind)
}

/// The options of the engine that dash started, without what differs at every start.
pub fn engine_options(root: u32) -> Result<Vec<String>> {
    for (pid, _) in tree(root)? {
        let Some(line) = open(pid).and_then(|process| command_line(&process)) else {
            continue;
        };
        if pid == root || line.contains("--type=") || !line.contains("--embedded-browser") {
            continue;
        }
        let changes = [
            "mojo",
            "webview-exe-name",
            "user-data-dir",
            "parent",
            "handle",
        ];
        let mut options: Vec<String> = line
            .split(" --")
            .skip(1)
            .map(str::trim)
            .filter(|option| !changes.iter().any(|it| option.contains(it)))
            .map(str::to_owned)
            .collect();
        options.sort();
        return Ok(options);
    }
    anyhow::bail!("the engine does not run")
}

fn command_line(process: &Process) -> Option<String> {
    // A UNICODE_STRING, then the text it points to. Aligned for its pointer.
    let mut buffer = vec![0u64; 8192];
    let size = (buffer.len() * 8) as u32;
    let mut used = 0;
    // SAFETY: The buffer is valid for `size` bytes, and `used` is an out pointer.
    let status = unsafe {
        NtQueryInformationProcess(
            process.0,
            ProcessCommandLineInformation,
            buffer.as_mut_ptr().cast(),
            size,
            &mut used,
        )
    };
    status.ok().ok()?;
    // SAFETY: On success the buffer starts with a UNICODE_STRING whose text lies
    // in the same buffer, which is still alive.
    let text = unsafe {
        let text = &*buffer.as_ptr().cast::<UNICODE_STRING>();
        std::slice::from_raw_parts(text.Buffer.0, usize::from(text.Length) / 2)
    };
    Some(String::from_utf16_lossy(text))
}

/// Which of these exact processes still run.
pub fn still_running(processes: &[(u32, u64)]) -> Result<Vec<u32>> {
    let entries = snapshot()?;
    let same = |(pid, created): &&(u32, u64)| {
        entries
            .get(pid)
            .is_some_and(|entry| entry.created == *created)
    };
    Ok(processes.iter().filter(same).map(|(pid, _)| *pid).collect())
}

fn descendants(root: u32, entries: &HashMap<u32, Entry>) -> Vec<u32> {
    // It has ended, and others whose parent had the same number once are not its own.
    if !entries.contains_key(&root) {
        return Vec::new();
    }
    let mut found = vec![root];
    let mut index = 0;
    while let Some(&parent) = found.get(index) {
        let started = entries.get(&parent).map_or(0, |entry| entry.created);
        let children = entries.iter().filter(|(pid, entry)| {
            // Windows reuses process ids, so a real child must be younger.
            entry.parent == parent && entry.created >= started && !found.contains(pid)
        });
        let children: Vec<u32> = children.map(|(&pid, _)| pid).collect();
        found.extend(children);
        index += 1;
    }
    found
}

fn snapshot() -> Result<HashMap<u32, Entry>> {
    let mut entries = HashMap::new();
    let mut entry = PROCESSENTRY32W {
        dwSize: size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    // SAFETY: `entry` is valid with its size set. `Owned` closes the new handle.
    unsafe {
        let list = Owned::new(CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0)?);
        let mut more = Process32FirstW(*list, &mut entry).is_ok();
        while more {
            let pid = entry.th32ProcessID;
            let created = open(pid)
                .and_then(|process| times(&process).ok())
                .map_or(0, |(created, _)| created);
            let parent = entry.th32ParentProcessID;
            let threads = entry.cntThreads;
            entries.insert(
                pid,
                Entry {
                    parent,
                    created,
                    threads,
                },
            );
            more = Process32NextW(*list, &mut entry).is_ok();
        }
    }
    Ok(entries)
}

struct Process(HANDLE);

impl Drop for Process {
    fn drop(&mut self) {
        // SAFETY: The handle came from OpenProcess and is closed once.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

fn open(pid: u32) -> Option<Process> {
    let access = PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_VM_READ;
    // SAFETY: OpenProcess fails cleanly for missing or protected processes.
    unsafe { OpenProcess(access, false, pid) }
        .or_else(|_| {
            // SAFETY: As above.
            unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }
        })
        .ok()
        .map(Process)
}

fn memory(process: &Process) -> Result<PROCESS_MEMORY_COUNTERS_EX2> {
    let mut counters = PROCESS_MEMORY_COUNTERS_EX2::default();
    let size = size_of::<PROCESS_MEMORY_COUNTERS_EX2>() as u32;
    // SAFETY: Windows accepts the larger EX2 structure when its size is given.
    unsafe {
        GetProcessMemoryInfo(
            process.0,
            (&raw mut counters).cast::<PROCESS_MEMORY_COUNTERS>(),
            size,
        )?;
    }
    Ok(counters)
}

/// Creation time, and total CPU time used.
fn times(process: &Process) -> Result<(u64, u64)> {
    let ticks =
        |time: FILETIME| (u64::from(time.dwHighDateTime) << 32) | u64::from(time.dwLowDateTime);
    let (mut created, mut exited, mut kernel, mut user) = Default::default();
    // SAFETY: The handle is open and the out pointers are valid.
    unsafe { GetProcessTimes(process.0, &mut created, &mut exited, &mut kernel, &mut user)? };
    Ok((ticks(created), ticks(kernel) + ticks(user)))
}

/// Free and total RAM in bytes.
pub fn system_memory() -> Result<(u64, u64)> {
    let mut status = MEMORYSTATUSEX {
        dwLength: size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    // SAFETY: The structure is valid and its size is set.
    unsafe { GlobalMemoryStatusEx(&mut status)? };
    Ok((status.ullAvailPhys, status.ullTotalPhys))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(parent: u32, created: u64) -> Entry {
        Entry {
            parent,
            created,
            threads: 1,
        }
    }

    #[test]
    fn grandchildren_count_but_reused_ids_do_not() {
        let entries = HashMap::from([
            (10, entry(1, 100)),
            (11, entry(10, 110)),
            (12, entry(11, 120)),
            // Older than its "parent": the real parent ended long ago.
            (13, entry(10, 50)),
            (14, entry(1, 130)),
        ]);
        let mut found = descendants(10, &entries);
        found.sort();
        assert_eq!(found, [10, 11, 12]);
    }

    #[test]
    fn this_process_can_be_measured() {
        let usage = measure_tree(std::process::id()).unwrap();
        assert!(usage.processes >= 1);
        assert!(usage.root_working_set > 0 && usage.committed > 0);
    }
}
