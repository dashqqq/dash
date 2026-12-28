//! Starts a program that gets nothing of dash but its input and output.
//!
//! `std::process::Command` hands over every handle that may be inherited. What a library left
//! open went from dash to the next dash, and from there to the one after it.

use std::{
    ffi::{OsStr, c_void},
    mem::size_of,
    os::windows::ffi::OsStrExt,
    path::Path,
};

use anyhow::{Result, ensure};
use windows::{
    Win32::{
        Foundation::{
            CloseHandle, HANDLE, HANDLE_FLAG_INHERIT, INVALID_HANDLE_VALUE, SetHandleInformation,
        },
        System::{
            Console::{GetStdHandle, STD_ERROR_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE},
            Threading::{
                CreateProcessW, DeleteProcThreadAttributeList, EXTENDED_STARTUPINFO_PRESENT,
                InitializeProcThreadAttributeList, LPPROC_THREAD_ATTRIBUTE_LIST,
                PROC_THREAD_ATTRIBUTE_HANDLE_LIST, PROCESS_INFORMATION, STARTF_USESTDHANDLES,
                STARTUPINFOEXW, UpdateProcThreadAttribute,
            },
        },
    },
    core::{PCWSTR, PWSTR},
};

/// Starts it and returns the number of its process.
pub fn start(program: &Path, args: &[String]) -> Result<u32> {
    let name = wide(program.as_os_str())?;
    let mut line = command_line(program.as_os_str(), args)?;
    // SAFETY: Only asks for the three handles that dash itself was given.
    let given = unsafe {
        [STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, STD_ERROR_HANDLE]
            .map(|which| GetStdHandle(which).unwrap_or_default())
    };
    let mut handles: Vec<HANDLE> = Vec::new();
    for handle in given {
        let is_there = !handle.is_invalid() && handle != INVALID_HANDLE_VALUE;
        // SAFETY: A handle of this process, which stays open until it ends.
        let passes = is_there
            && unsafe { SetHandleInformation(handle, HANDLE_FLAG_INHERIT.0, HANDLE_FLAG_INHERIT) }
                .is_ok();
        if passes && !handles.contains(&handle) {
            handles.push(handle);
        }
    }

    let mut about = STARTUPINFOEXW::default();
    about.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
    let mut list = Vec::new();
    if !handles.is_empty() {
        [
            about.StartupInfo.hStdInput,
            about.StartupInfo.hStdOutput,
            about.StartupInfo.hStdError,
        ] = given.map(|it| {
            if handles.contains(&it) {
                it
            } else {
                HANDLE::default()
            }
        });
        about.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
        let mut length = 0;
        // SAFETY: The first call only asks for the length. The second gets that much, aligned
        // for pointers. `handles` and `list` live until the process is there.
        unsafe {
            let _ = InitializeProcThreadAttributeList(None, 1, None, &mut length);
            ensure!(length > 0, "no room for the attributes");
            list = vec![0_usize; length.div_ceil(size_of::<usize>())];
            let attributes = LPPROC_THREAD_ATTRIBUTE_LIST(list.as_mut_ptr().cast::<c_void>());
            InitializeProcThreadAttributeList(Some(attributes), 1, None, &mut length)?;
            about.lpAttributeList = attributes;
            UpdateProcThreadAttribute(
                attributes,
                0,
                PROC_THREAD_ATTRIBUTE_HANDLE_LIST as usize,
                Some(handles.as_ptr().cast::<c_void>()),
                size_of::<HANDLE>() * handles.len(),
                None,
                None,
            )?;
        }
    }
    let mut made = PROCESS_INFORMATION::default();
    // SAFETY: All of it lives until the call returns, and the command line may be written to.
    let started = unsafe {
        CreateProcessW(
            PCWSTR(name.as_ptr()),
            Some(PWSTR(line.as_mut_ptr())),
            None,
            None,
            !handles.is_empty(),
            EXTENDED_STARTUPINFO_PRESENT,
            None,
            PCWSTR::null(),
            &about.StartupInfo,
            &mut made,
        )
    };
    if !list.is_empty() {
        // SAFETY: It was initialized above and is not used any more.
        unsafe { DeleteProcThreadAttributeList(about.lpAttributeList) };
    }
    started?;
    // SAFETY: Both came from the call and belong to this process.
    unsafe {
        CloseHandle(made.hThread)?;
        CloseHandle(made.hProcess)?;
    }
    Ok(made.dwProcessId)
}

fn wide(text: &OsStr) -> Result<Vec<u16>> {
    let mut units: Vec<u16> = text.encode_wide().collect();
    ensure!(!units.contains(&0), "a zero in a name");
    units.push(0);
    Ok(units)
}

/// As `CommandLineToArgvW` takes it apart again.
fn command_line(program: &OsStr, args: &[String]) -> Result<Vec<u16>> {
    let quote = u16::from(b'"');
    let slash = u16::from(b'\\');
    let mut line = vec![quote];
    line.extend(program.encode_wide());
    line.push(quote);
    for arg in args {
        line.extend([u16::from(b' '), quote]);
        let mut slashes = 0;
        for unit in arg.encode_utf16() {
            if unit == quote {
                // Those before a quotation mark count double, and one is for itself.
                line.extend(std::iter::repeat_n(slash, slashes + 1));
            }
            slashes = if unit == slash { slashes + 1 } else { 0 };
            line.push(unit);
        }
        line.extend(std::iter::repeat_n(slash, slashes));
        line.push(quote);
    }
    ensure!(!line.contains(&0), "a zero in an option");
    line.push(0);
    Ok(line)
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::{
        Foundation::{HLOCAL, LocalFree},
        UI::Shell::CommandLineToArgvW,
    };

    #[test]
    fn options_arrive_as_they_were() {
        let args = [
            "--profile",
            r"C:\a folder\",
            r#"say "hi""#,
            r#"\\"x\"#,
            "",
            "ä b",
            r"\\server\x",
        ]
        .map(str::to_owned);
        let line = command_line(OsStr::new(r"C:\Program Files\dash.exe"), &args).unwrap();
        let mut count = 0;
        // SAFETY: The line ends with a zero. The list is freed after it was copied.
        let found: Vec<String> = unsafe {
            let list = CommandLineToArgvW(PCWSTR(line.as_ptr()), &mut count);
            let found = (0..count as usize)
                .map(|at| (*list.add(at)).to_string().unwrap())
                .collect();
            LocalFree(Some(HLOCAL(list.cast())));
            found
        };
        assert_eq!(found[0], r"C:\Program Files\dash.exe");
        assert_eq!(found[1..], args);
        assert!(command_line(OsStr::new("x"), &["a\0b".into()]).is_err());
    }
}
