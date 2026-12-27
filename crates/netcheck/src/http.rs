//! Asks a server for its first line with WinHTTP, which uses the certificates and the
//! proxy of Windows. No cookies, no sign-in, no redirects, and a bad certificate ends it.

use std::{
    ffi::c_void,
    ptr,
    sync::{
        Mutex, PoisonError,
        atomic::{AtomicU32, Ordering},
    },
    time::Duration,
};

use windows::{
    Win32::{
        Foundation::{FILETIME, SYSTEMTIME},
        Networking::WinHttp::{
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_AUTOLOGON_SECURITY_LEVEL_HIGH,
            WINHTTP_CALLBACK_FLAG_SECURE_FAILURE, WINHTTP_CALLBACK_STATUS_SECURE_FAILURE,
            WINHTTP_DISABLE_AUTHENTICATION, WINHTTP_DISABLE_COOKIES, WINHTTP_DISABLE_KEEP_ALIVE,
            WINHTTP_DISABLE_REDIRECTS, WINHTTP_FLAG_SECURE, WINHTTP_OPEN_REQUEST_FLAGS,
            WINHTTP_OPTION_AUTOLOGON_POLICY, WINHTTP_OPTION_DISABLE_FEATURE, WINHTTP_QUERY_DATE,
            WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_FLAG_SYSTEMTIME, WINHTTP_QUERY_STATUS_CODE,
            WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest,
            WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest,
            WinHttpSetOption, WinHttpSetStatusCallback, WinHttpSetTimeouts,
        },
        System::{SystemInformation::GetSystemTime, Time::SystemTimeToFileTime},
    },
    core::{Error, HSTRING, PCWSTR, w},
};

use crate::{Internet, Target};

/// The page that Windows itself uses to see whether it is online.
const TEST_HOST: &str = "www.msftconnecttest.com";
const TEST_PAGE: PCWSTR = w!("/connecttest.txt");
const TEST_TEXT: &[u8] = b"Microsoft Connect Test";
/// A clock that is wrong by less does not break certificates.
const CLOCK_LIMIT: Duration = Duration::from_secs(24 * 3600);
const LIMIT: i32 = 8000;

/// Windows' number of the error, and what is wrong with the certificate.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Failure {
    pub code: u32,
    pub certificate: u32,
}

pub(crate) struct Handle(pub *mut c_void);

impl Handle {
    pub fn new(handle: *mut c_void) -> Result<Self, Failure> {
        if handle.is_null() {
            return Err(last(Error::from_thread(), 0));
        }
        Ok(Self(handle))
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: It came from WinHTTP and is closed once.
        let _ = unsafe { WinHttpCloseHandle(self.0) };
    }
}

/// One for all requests of this crate. Windows leaves a handle open for each session that sent
/// something, even after it is closed. What a request needs is set on the request.
pub(crate) fn session() -> Result<*mut c_void, Failure> {
    static ONE: Mutex<Option<Session>> = Mutex::new(None);
    let mut one = ONE.lock().unwrap_or_else(PoisonError::into_inner);
    if one.is_none() {
        let access = WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY;
        let none = PCWSTR::null();
        // SAFETY: The name ends with a zero.
        *one = Some(Session(Handle::new(unsafe {
            WinHttpOpen(w!("dash"), access, none, none, 0)
        })?));
    }
    // It stays open until dash ends.
    Ok(one.as_ref().map_or(ptr::null_mut(), |it| it.0.0))
}

struct Session(Handle);

// SAFETY: WinHTTP allows a session to be used by several threads at once.
unsafe impl Send for Session {}

pub(crate) fn last(error: Error, certificate: u32) -> Failure {
    Failure {
        // The low half is the number that WinHTTP documents.
        code: error.code().0 as u32 & 0xffff,
        certificate,
    }
}

struct Answer {
    status: u16,
    /// By the clock of the server.
    date: Option<SYSTEMTIME>,
    text: Vec<u8>,
}

unsafe extern "system" fn on_status(
    _: *mut c_void,
    context: usize,
    status: u32,
    information: *mut c_void,
    size: u32,
) {
    if status == WINHTTP_CALLBACK_STATUS_SECURE_FAILURE
        && context != 0
        && !information.is_null()
        && size as usize >= size_of::<u32>()
    {
        // SAFETY: `ask_for` gives the address of a number that outlives the request, and
        // WinHTTP documents that a number is passed here.
        unsafe {
            let wrong = information.cast::<u32>().read_unaligned();
            (*(context as *const AtomicU32)).fetch_or(wrong, Ordering::Relaxed);
        }
    }
}

fn ask_for(target: &Target, verb: PCWSTR, path: PCWSTR) -> Result<Answer, Failure> {
    let certificate = AtomicU32::new(0);
    let host = if target.host.contains(':') {
        format!("[{}]", target.host)
    } else {
        target.host.clone()
    };
    let host = HSTRING::from(host);
    let secure = if target.secure {
        WINHTTP_FLAG_SECURE
    } else {
        WINHTTP_OPEN_REQUEST_FLAGS(0)
    };
    let failed = |error| last(error, certificate.load(Ordering::Relaxed));
    let none = PCWSTR::null();
    // SAFETY: The strings end with a zero and live until the end, as does `certificate`,
    // whose address the callback gets. The handles close before it is gone. Buffers have
    // the stated sizes. Everything is synchronous.
    unsafe {
        let connection = Handle::new(WinHttpConnect(session()?, &host, target.port, 0))?;
        let request = Handle::new(WinHttpOpenRequest(
            connection.0,
            verb,
            path,
            none,
            none,
            ptr::null(),
            secure,
        ))?;
        WinHttpSetTimeouts(request.0, LIMIT, LIMIT, LIMIT, LIMIT).map_err(failed)?;
        // Each check makes a connection of its own, or it would tell about an earlier one.
        let off = WINHTTP_DISABLE_COOKIES
            | WINHTTP_DISABLE_REDIRECTS
            | WINHTTP_DISABLE_AUTHENTICATION
            | WINHTTP_DISABLE_KEEP_ALIVE;
        for (option, value) in [
            (WINHTTP_OPTION_DISABLE_FEATURE, off),
            (
                WINHTTP_OPTION_AUTOLOGON_POLICY,
                WINHTTP_AUTOLOGON_SECURITY_LEVEL_HIGH,
            ),
        ] {
            WinHttpSetOption(Some(request.0), option, Some(&value.to_ne_bytes()))
                .map_err(failed)?;
        }
        WinHttpSetStatusCallback(
            request.0,
            Some(on_status),
            WINHTTP_CALLBACK_FLAG_SECURE_FAILURE,
            0,
        );
        let context = &raw const certificate as usize;
        WinHttpSendRequest(request.0, None, None, 0, 0, context).map_err(failed)?;
        WinHttpReceiveResponse(request.0, ptr::null_mut()).map_err(failed)?;

        let mut status = 0u32;
        let mut size = size_of::<u32>() as u32;
        WinHttpQueryHeaders(
            request.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            none,
            Some((&raw mut status).cast()),
            &mut size,
            ptr::null_mut(),
        )
        .map_err(failed)?;
        let mut date = SYSTEMTIME::default();
        let mut size = size_of::<SYSTEMTIME>() as u32;
        let dated = WinHttpQueryHeaders(
            request.0,
            WINHTTP_QUERY_DATE | WINHTTP_QUERY_FLAG_SYSTEMTIME,
            none,
            Some((&raw mut date).cast()),
            &mut size,
            ptr::null_mut(),
        );
        let mut text = vec![0u8; 256];
        let mut read = 0;
        // An answer to HEAD has no text.
        let _ = WinHttpReadData(
            request.0,
            text.as_mut_ptr().cast(),
            text.len() as u32,
            &mut read,
        );
        text.truncate(read as usize);
        Ok(Answer {
            status: status.try_into().unwrap_or_default(),
            date: dated.is_ok().then_some(date),
            text,
        })
    }
}

/// The status of the site's answer to a request for its front page.
pub fn ask(target: &Target) -> Result<u16, Failure> {
    ask_for(target, w!("HEAD"), w!("/")).map(|answer| answer.status)
}

/// Whether the internet can be reached, and how far the clock of this PC is off.
pub fn internet() -> (Internet, Option<Duration>) {
    let target = Target {
        secure: false,
        host: TEST_HOST.into(),
        port: 80,
    };
    match ask_for(&target, w!("GET"), TEST_PAGE) {
        Ok(answer) if answer.text.starts_with(TEST_TEXT) => {
            // SAFETY: Returns a structure and touches nothing else.
            let own = unsafe { GetSystemTime() };
            let off = answer.date.and_then(|theirs| apart(&own, &theirs));
            (Internet::Yes, off.filter(|&off| off > CLOCK_LIMIT))
        }
        Ok(_) => (Internet::SignIn, None),
        Err(failure) => (Internet::No(failure), None),
    }
}

fn apart(one: &SYSTEMTIME, other: &SYSTEMTIME) -> Option<Duration> {
    let ticks = |time: &SYSTEMTIME| {
        let mut file = FILETIME::default();
        // SAFETY: Both pointers are valid.
        unsafe { SystemTimeToFileTime(time, &mut file) }.ok()?;
        Some((u64::from(file.dwHighDateTime) << 32) | u64::from(file.dwLowDateTime))
    };
    // In units of 100 ns.
    Some(Duration::from_nanos(
        ticks(one)?.abs_diff(ticks(other)?).saturating_mul(100),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_are_compared() {
        let day = |day| SYSTEMTIME {
            wYear: 2026,
            wMonth: 3,
            wDay: day,
            ..Default::default()
        };
        let two_days = Duration::from_secs(2 * 24 * 3600);
        assert_eq!(apart(&day(1), &day(3)), Some(two_days));
        assert_eq!(apart(&day(3), &day(1)), Some(two_days));
        assert_eq!(apart(&day(1), &SYSTEMTIME::default()), None);
    }
}
