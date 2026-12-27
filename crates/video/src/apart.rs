//! Runs `join` in a process of its own. It may only write into one empty folder, start
//! nothing, and use a limited amount of memory. If a prepared film breaks the media tools of
//! Windows, that process ends, and dash does not.

use std::{
    fs,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use windows::{
    Win32::{
        Foundation::{CloseHandle, HANDLE, HLOCAL, LocalFree, WAIT_OBJECT_0},
        Security::{
            ACL,
            Authorization::{
                ConvertStringSecurityDescriptorToSecurityDescriptorW, ConvertStringSidToSidW,
                SDDL_REVISION_1, SE_FILE_OBJECT, SetNamedSecurityInfoW,
            },
            CreateRestrictedToken, DISABLE_MAX_PRIVILEGE, GetSecurityDescriptorSacl,
            LABEL_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID, SID_AND_ATTRIBUTES,
            SetTokenInformation, TOKEN_ADJUST_DEFAULT, TOKEN_ASSIGN_PRIMARY, TOKEN_DUPLICATE,
            TOKEN_MANDATORY_LABEL, TOKEN_QUERY, TokenIntegrityLevel,
        },
        System::{
            JobObjects::{
                AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_ACTIVE_PROCESS,
                JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
                JOB_OBJECT_LIMIT_PROCESS_MEMORY, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
                JobObjectExtendedLimitInformation, SetInformationJobObject,
            },
            SystemServices::SE_GROUP_INTEGRITY,
            Threading::{
                CREATE_NO_WINDOW, CREATE_SUSPENDED, CreateProcessAsUserW, GetCurrentProcess,
                GetExitCodeProcess, OpenProcessToken, PROCESS_INFORMATION, ResumeThread,
                STARTUPINFOW, TerminateProcess, WaitForSingleObject,
            },
        },
    },
    core::{BOOL, HSTRING, PCWSTR, PWSTR, Result, w},
};

use crate::{
    Fault,
    join::{join, sections},
};

/// What dash is started with to do this.
pub const ARGUMENT: &str = "--join-film";
const OUT: &str = "out";
const FILM: &str = "film.mp4";
/// Far more than it needs, but not all of the PC.
const MEMORY: usize = 1 << 30;
/// Without a single new byte for so long, it hangs.
const PATIENCE: Duration = Duration::from_secs(60);
const TICK: u32 = 100;

const FAULTS: [Fault; 7] = [
    Fault::Protected,
    Fault::Unknown,
    Fault::Broken,
    Fault::Mixed,
    Fault::NoTools,
    Fault::DiskFull,
    Fault::File,
];
/// So that these are not mistaken for something that Windows says.
const FIRST: u32 = 40;

/// The other process does this and nothing else. Returns how it should end.
pub fn run(folder: &Path) -> i32 {
    let number = |fault| FAULTS.iter().position(|&it| it == fault).unwrap_or(0) as u32;
    match join(&sections(folder), &folder.join(OUT).join(FILM)) {
        Ok(()) => 0,
        Err(fault) => (FIRST + number(fault)) as i32,
    }
}

struct Owned(HANDLE);

impl Drop for Owned {
    fn drop(&mut self) {
        // SAFETY: It belongs to this value and is closed once.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

/// Which programs may write to this place: "LW" for those with few rights, "ME" for all of
/// the user's usual ones.
fn label(path: &Path, level: &str) -> Result<()> {
    let text = HSTRING::from(format!("S:(ML;OICI;NW;;;{level})"));
    let mut descriptor = PSECURITY_DESCRIPTOR::default();
    // SAFETY: Valid out pointers. The list lives inside the descriptor, which is freed after
    // its last use.
    unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            &text,
            SDDL_REVISION_1,
            &mut descriptor,
            None,
        )?;
        let (mut there, mut usual) = (BOOL::default(), BOOL::default());
        let mut list: *mut ACL = std::ptr::null_mut();
        let found = GetSecurityDescriptorSacl(descriptor, &mut there, &mut list, &mut usual);
        let set = found.and_then(|()| {
            SetNamedSecurityInfoW(
                &HSTRING::from(path),
                SE_FILE_OBJECT,
                LABEL_SECURITY_INFORMATION,
                None,
                None,
                None,
                Some(list),
            )
            .ok()
        });
        LocalFree(Some(HLOCAL(descriptor.0)));
        set
    }
}

/// dash's own rights, without privileges and with the level that browsers give to pages.
fn few_rights() -> Result<Owned> {
    // SAFETY: Valid out pointers. Every handle is owned at once, and the level is freed after
    // its last use.
    unsafe {
        let mut own = HANDLE::default();
        let access = TOKEN_DUPLICATE | TOKEN_QUERY | TOKEN_ADJUST_DEFAULT | TOKEN_ASSIGN_PRIMARY;
        OpenProcessToken(GetCurrentProcess(), access, &mut own)?;
        let own = Owned(own);
        let mut less = HANDLE::default();
        CreateRestrictedToken(own.0, DISABLE_MAX_PRIVILEGE, None, None, None, &mut less)?;
        let less = Owned(less);
        let mut level = PSID::default();
        ConvertStringSidToSidW(w!("S-1-16-4096"), &mut level)?;
        let low = TOKEN_MANDATORY_LABEL {
            Label: SID_AND_ATTRIBUTES {
                Sid: level,
                Attributes: SE_GROUP_INTEGRITY as u32,
            },
        };
        let size = size_of::<TOKEN_MANDATORY_LABEL>() as u32;
        let set = SetTokenInformation(less.0, TokenIntegrityLevel, (&raw const low).cast(), size);
        LocalFree(Some(HLOCAL(level.0)));
        set.map(|()| less)
    }
}

/// Everything in it ends with the last handle to it, also if dash is stopped by force.
fn job() -> Result<Owned> {
    // SAFETY: The structure has the size and kind that are stated.
    unsafe {
        let job = Owned(CreateJobObjectW(None, None)?);
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE
            | JOB_OBJECT_LIMIT_ACTIVE_PROCESS
            | JOB_OBJECT_LIMIT_PROCESS_MEMORY
            | JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION;
        limits.BasicLimitInformation.ActiveProcessLimit = 1;
        limits.ProcessMemoryLimit = MEMORY;
        let size = size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32;
        let what = JobObjectExtendedLimitInformation;
        SetInformationJobObject(job.0, what, (&raw const limits).cast(), size)?;
        Ok(job)
    }
}

/// Makes the film from what is in this folder, and returns where it is. `None` if it was
/// stopped. `program` is dash itself.
pub fn join_apart(
    program: &Path,
    folder: &Path,
    stopped: impl Fn() -> bool,
) -> std::result::Result<Option<PathBuf>, Fault> {
    let out = folder.join(OUT);
    let film = out.join(FILM);
    // From an earlier try.
    if out.exists() {
        fs::remove_dir_all(&out)?;
    }
    fs::create_dir(&out)?;
    // Some disks know no levels. There every program can write anyway.
    let _ = label(&out, "LW");
    let code = start(program, folder, &film, stopped).map_err(|_| Fault::File);
    if !matches!(code, Ok(Some(0))) {
        // Half a film is of no use, and can be large.
        let _ = fs::remove_dir_all(&out);
    }
    let Some(code) = code? else { return Ok(None) };
    if code != 0 {
        let fault = code
            .checked_sub(FIRST)
            .and_then(|at| FAULTS.get(at as usize));
        return Err(fault.copied().unwrap_or(Fault::Broken));
    }
    // Not a link to another place, if that process has been taken over.
    if !fs::symlink_metadata(&film).is_ok_and(|it| it.is_file()) {
        let _ = fs::remove_dir_all(&out);
        return Err(Fault::Broken);
    }
    // It becomes a file like all others of the user.
    let _ = label(&film, "ME");
    Ok(Some(film))
}

fn start(
    program: &Path,
    folder: &Path,
    film: &Path,
    stopped: impl Fn() -> bool,
) -> Result<Option<u32>> {
    let (token, job) = (few_rights()?, job()?);
    // Windows allows no quotation mark in a name, and a folder never ends in a backslash here.
    let line = format!(
        "\"{}\" {ARGUMENT} \"{}\"",
        program.display(),
        folder.display()
    );
    let mut line: Vec<u16> = line.encode_utf16().chain([0]).collect();
    let mut info = PROCESS_INFORMATION::default();
    let startup = STARTUPINFOW {
        cb: size_of::<STARTUPINFOW>() as u32,
        ..Default::default()
    };
    // SAFETY: All strings end with a zero and outlive the call, and Windows may change the
    // command line. The new process inherits no handle. Both of its handles are owned at once.
    unsafe {
        CreateProcessAsUserW(
            Some(token.0),
            &HSTRING::from(program),
            Some(PWSTR(line.as_mut_ptr())),
            None,
            None,
            false,
            CREATE_SUSPENDED | CREATE_NO_WINDOW,
            None,
            PCWSTR::null(),
            &startup,
            &mut info,
        )?;
        let (process, thread) = (Owned(info.hProcess), Owned(info.hThread));
        // It has not run a single step yet.
        if let Err(error) = AssignProcessToJobObject(job.0, process.0) {
            let _ = TerminateProcess(process.0, 1);
            return Err(error);
        }
        ResumeThread(thread.0);
        let (mut long, mut since) = (0, Instant::now());
        while WaitForSingleObject(process.0, TICK) != WAIT_OBJECT_0 {
            let now = fs::metadata(film).map_or(0, |it| it.len());
            if now != long {
                (long, since) = (now, Instant::now());
            }
            // Closing the job ends it.
            if stopped() {
                return Ok(None);
            }
            if since.elapsed() > PATIENCE {
                return Ok(Some(1));
            }
        }
        let mut code = 0;
        GetExitCodeProcess(process.0, &mut code)?;
        Ok(Some(code))
    }
}
