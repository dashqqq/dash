//! One request for a piece of a file, with WinHTTP: the certificates and the proxy of
//! Windows, no sign-in of Windows, and no redirect that dash does not look at first.

use std::{
    ffi::c_void,
    ptr,
    sync::{Mutex, PoisonError},
};

use windows::{
    Win32::Foundation::{FILETIME, SYSTEMTIME},
    Win32::Networking::WinHttp::{
        WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_AUTOLOGON_SECURITY_LEVEL_HIGH,
        WINHTTP_DISABLE_AUTHENTICATION, WINHTTP_DISABLE_COOKIES, WINHTTP_DISABLE_KEEP_ALIVE,
        WINHTTP_DISABLE_REDIRECTS, WINHTTP_FLAG_SECURE, WINHTTP_OPEN_REQUEST_FLAGS,
        WINHTTP_OPTION_AUTOLOGON_POLICY, WINHTTP_OPTION_DISABLE_FEATURE,
        WINHTTP_OPTION_ENABLE_HTTP_PROTOCOL, WINHTTP_OPTION_HTTP_PROTOCOL_USED,
        WINHTTP_OPTION_HTTP2_RECEIVE_WINDOW, WINHTTP_OPTION_RECEIVE_RESPONSE_TIMEOUT,
        WINHTTP_PROTOCOL_FLAG_HTTP2, WINHTTP_PROTOCOL_FLAG_HTTP3, WINHTTP_QUERY_CUSTOM,
        WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_STATUS_CODE, WinHttpCloseHandle, WinHttpConnect,
        WinHttpOpen, WinHttpOpenRequest, WinHttpQueryDataAvailable, WinHttpQueryHeaders,
        WinHttpQueryOption, WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest,
        WinHttpSetOption, WinHttpSetTimeouts, WinHttpTimeToSystemTime,
    },
    Win32::System::Time::SystemTimeToFileTime,
    core::{Error, HSTRING, PCWSTR, w},
};

use crate::{Trouble, Version};

/// For finding the server and connecting to it.
const CONNECT: i32 = 15_000;
/// How long a connection may be silent. A paused download ends its connections this way as
/// well, if nothing comes.
const SILENCE: i32 = 8_000;
/// Until the first line of the answer. Some servers prepare a file first.
const ANSWER: u32 = 30_000;
/// How much HTTP/2 may send without being asked. The usual 64 KB would slow down every line
/// with a long delay.
const AHEAD: u32 = 16 << 20;
const REDIRECTS: usize = 10;

/// What a connection speaks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Protocol {
    #[default]
    One,
    Two,
    Three,
}

struct Handle(*mut c_void);

// SAFETY: WinHTTP handles may be used from any thread, and this one is only used by the
// thread that owns it.
unsafe impl Send for Handle {}

impl Handle {
    fn new(handle: *mut c_void) -> Result<Self, Trouble> {
        match handle.is_null() {
            true => Err(trouble(Error::from_thread())),
            false => Ok(Self(handle)),
        }
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: It came from WinHTTP and is closed once.
        let _ = unsafe { WinHttpCloseHandle(self.0) };
    }
}

/// Sessions that are free, with the name that they give themselves.
static FREE: Mutex<Vec<(String, Handle)>> = Mutex::new(Vec::new());
/// More than this many are closed instead.
const KEPT: usize = 32;

/// A session for one request at a time. Windows leaves a handle open for each session that sent
/// something, even after it is closed, so they are used again.
struct Session {
    /// Always there until the end.
    handle: Option<Handle>,
    agent: String,
    private: bool,
}

impl Session {
    fn new(agent: &str, private: bool) -> Result<Self, Trouble> {
        let mut free = FREE.lock().unwrap_or_else(PoisonError::into_inner);
        // A private window never gets one that others have used.
        let known = free.iter().position(|(name, _)| !private && name == agent);
        let handle = match known.map(|at| free.swap_remove(at)) {
            Some((_, handle)) => handle,
            None => {
                let access = WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY;
                let none = PCWSTR::null();
                // SAFETY: The name ends with a zero and lives until the end.
                Handle::new(unsafe { WinHttpOpen(&HSTRING::from(agent), access, none, none, 0) })?
            }
        };
        Ok(Self {
            handle: Some(handle),
            agent: agent.to_owned(),
            private,
        })
    }

    fn handle(&self) -> &Handle {
        self.handle.as_ref().expect("there until the end")
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let mut free = FREE.lock().unwrap_or_else(PoisonError::into_inner);
        // Nor does it leave one behind.
        if !self.private
            && free.len() < KEPT
            && let Some(handle) = self.handle.take()
        {
            free.push((std::mem::take(&mut self.agent), handle));
        }
    }
}

fn trouble(error: Error) -> Trouble {
    // The low half is the number that WinHTTP documents.
    match error.code().0 as u32 & 0xffff {
        // Wrong name, date, issuer, purpose or signature, or taken back.
        12037 | 12038 | 12045 | 12057 | 12169 | 12170 | 12175 | 12179 => Trouble::Certificate,
        // The server wants to know who the user is by a certificate.
        12044 => Trouble::NotOurs,
        _ => Trouble::Network,
    }
}

pub struct Ask<'a> {
    pub url: &'a str,
    pub agent: &'a str,
    /// The page that asked. Only its own site is told, and only which site it is.
    pub referrer: &'a str,
    /// The cookies of the browser for an address, for this request only.
    pub cookies: &'a dyn Fn(&str) -> String,
    /// Whether an address may be asked at all. Redirects are asked about too.
    pub allows: &'a dyn Fn(&str) -> bool,
    pub from: u64,
    /// The one after the last byte, or everything.
    pub to: Option<u64>,
    /// Only if the file is still this version.
    pub same: Option<&'a Version>,
    pub best: Protocol,
    /// For a private window. It shares nothing with other requests.
    pub private: bool,
}

/// The beginning of an answer, and the way to read the rest.
pub struct Answer {
    // Closed in this order.
    request: Handle,
    _connection: Handle,
    _session: Session,
    /// Where the redirects led.
    pub url: String,
    pub protocol: Protocol,
    /// The server can give any piece, and this is one.
    pub partial: bool,
    pub size: Option<u64>,
    /// A web page, which a site sends in place of a file that needs a form or a sign-in.
    pub is_page: bool,
    /// `None` if the server says nothing that identifies the version.
    pub mark: Option<String>,
}

/// Why the server gave no bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum No {
    Trouble(Trouble),
    /// "Slow down", with the seconds to wait if it says them.
    Slower(Option<u64>),
}

impl From<Trouble> for No {
    fn from(trouble: Trouble) -> Self {
        Self::Trouble(trouble)
    }
}

/// Host, port, whether it is encrypted, and the path with everything after it.
fn split(url: &str) -> Option<(&str, u16, bool, &str)> {
    let url = url.split('#').next()?;
    let (scheme, rest) = url.split_once("://")?;
    let secure = match scheme.to_ascii_lowercase().as_str() {
        "https" => true,
        "http" => false,
        _ => return None,
    };
    let at = rest.find(['/', '?']).unwrap_or(rest.len());
    let (authority, path) = rest.split_at(at);
    // A name or password in an address is not for dash.
    if authority.contains('@') {
        return None;
    }
    let (host, port) = match authority.rsplit_once(':') {
        Some((host, port)) if !port.ends_with(']') => (host, port.parse().ok()?),
        _ => (authority, if secure { 443 } else { 80 }),
    };
    (!host.is_empty()).then_some((host, port, secure, path))
}

/// What a site may be told about the page from which the user wants this address: which site
/// it is, and only if it is the same one. Empty otherwise. Browsers write it like this.
pub fn referrer(page: &str, url: &str) -> String {
    let (Some((host, port, secure, _)), Some((from, from_port, was_secure, _))) =
        (split(url), split(page))
    else {
        return String::new();
    };
    if (from, from_port, was_secure) != (host, port, secure) {
        return String::new();
    }
    let scheme = if secure { "https" } else { "http" };
    match (secure, port) {
        (true, 443) | (false, 80) => format!("{scheme}://{host}/"),
        _ => format!("{scheme}://{host}:{port}/"),
    }
}

/// Where a redirect leads. Never from an encrypted address to one that is not.
fn follow(from: &str, to: &str) -> Option<String> {
    let (host, _, secure, path) = split(from)?;
    let scheme = if secure { "https" } else { "http" };
    let start = from.split_once("://")?.1;
    let authority = &start[..start.find(['/', '?', '#']).unwrap_or(start.len())];
    let to = to.trim();
    let url = if to.contains("://") && !to.starts_with(['/', '?']) {
        to.to_owned()
    } else if let Some(rest) = to.strip_prefix("//") {
        format!("{scheme}://{rest}")
    } else if to.starts_with('/') {
        format!("{scheme}://{authority}{to}")
    } else {
        let folder = path.split('?').next()?;
        let folder = &folder[..folder.rfind('/').map_or(0, |at| at + 1)];
        let folder = if folder.is_empty() { "/" } else { folder };
        format!("{scheme}://{authority}{folder}{to}")
    };
    debug_assert!(!host.is_empty());
    let safe = split(&url)?.2 || !secure;
    (safe && !url.chars().any(char::is_control)).then_some(url)
}

/// The size of the whole file, if the piece begins where it should.
fn piece(range: &str, from: u64) -> Option<u64> {
    let (piece, size) = range.trim().strip_prefix("bytes ")?.split_once('/')?;
    let (start, end) = piece.split_once('-')?;
    let (start, end): (u64, u64) = (start.trim().parse().ok()?, end.trim().parse().ok()?);
    let size = size.trim().parse().ok()?;
    (start == from && end >= start && end < size).then_some(size)
}

pub fn get(ask: &Ask) -> Result<Answer, No> {
    let mut url = ask.url.to_owned();
    for _ in 0..REDIRECTS {
        if !(ask.allows)(&url) {
            return Err(Trouble::NotOurs.into());
        }
        match once(ask, &url)? {
            Step::Here(answer) => return Ok(*answer),
            Step::Else(to) => url = follow(&url, &to).ok_or(Trouble::NotOurs)?,
        }
    }
    Err(Trouble::NotOurs.into())
}

enum Step {
    Here(Box<Answer>),
    Else(String),
}

fn once(ask: &Ask, url: &str) -> Result<Step, No> {
    let (host, port, secure, path) = split(url).ok_or(Trouble::NotOurs)?;
    let path = match path.starts_with('/') {
        true => path.to_owned(),
        false => format!("/{path}"),
    };
    let mut headers = format!("Range: bytes={}-", ask.from);
    if let Some(to) = ask.to {
        headers += &(to - 1).to_string();
    }
    if let Some(version) = ask.same {
        headers += &format!("\r\nIf-Range: {}", version.mark);
    }
    // Some sites give a file only to visitors of their pages. Another site learns nothing.
    let referrer = referrer(ask.referrer, url);
    if !referrer.is_empty() {
        headers += &format!("\r\nReferer: {referrer}");
    }
    // For exactly this address, so that a redirect does not carry them to another site.
    let cookies = (ask.cookies)(url);
    if !cookies.is_empty() {
        headers += &format!("\r\nCookie: {cookies}");
    }
    let lines = headers.split("\r\n");
    if lines.clone().any(|line| line.chars().any(char::is_control)) {
        return Err(Trouble::NotOurs.into());
    }
    let headers: Vec<u16> = headers.encode_utf16().collect();
    let (host, path) = (HSTRING::from(host), HSTRING::from(path));
    let none = PCWSTR::null();
    // Each request has a session of its own meanwhile, or HTTP/2 would put all of them on one
    // connection.
    let session = Session::new(ask.agent, ask.private)?;
    // Closed before the session is free again.
    let (connection, request);
    // SAFETY: The strings end with a zero or carry their length, and live until the end. The
    // handles are used by this thread only. Everything is synchronous.
    unsafe {
        let session = session.handle();
        let set = |handle: &Handle, option: u32, value: u32| {
            WinHttpSetOption(Some(handle.0), option, Some(&value.to_ne_bytes()))
        };
        WinHttpSetTimeouts(session.0, CONNECT, CONNECT, CONNECT, SILENCE).map_err(trouble)?;
        set(session, WINHTTP_OPTION_RECEIVE_RESPONSE_TIMEOUT, ANSWER).map_err(trouble)?;
        // Older versions of Windows know less of these. Then it is HTTP/1.1.
        let protocols = match ask.best {
            Protocol::One => 0,
            Protocol::Two => WINHTTP_PROTOCOL_FLAG_HTTP2,
            Protocol::Three => WINHTTP_PROTOCOL_FLAG_HTTP2 | WINHTTP_PROTOCOL_FLAG_HTTP3,
        };
        let _ = set(session, WINHTTP_OPTION_ENABLE_HTTP_PROTOCOL, protocols);
        let _ = set(session, WINHTTP_OPTION_HTTP2_RECEIVE_WINDOW, AHEAD);
        connection = Handle::new(WinHttpConnect(session.0, &host, port, 0))?;
        let flags = match secure {
            true => WINHTTP_FLAG_SECURE,
            false => WINHTTP_OPEN_REQUEST_FLAGS(0),
        };
        let verb = w!("GET");
        let opened = WinHttpOpenRequest(connection.0, verb, &path, none, none, ptr::null(), flags);
        request = Handle::new(opened)?;
        let off = WINHTTP_DISABLE_COOKIES | WINHTTP_DISABLE_AUTHENTICATION | WINHTTP_DISABLE_REDIRECTS
            // A new connection each time, as with a new session.
            | WINHTTP_DISABLE_KEEP_ALIVE;
        set(&request, WINHTTP_OPTION_DISABLE_FEATURE, off).map_err(trouble)?;
        let high = WINHTTP_AUTOLOGON_SECURITY_LEVEL_HIGH;
        set(&request, WINHTTP_OPTION_AUTOLOGON_POLICY, high).map_err(trouble)?;
        WinHttpSendRequest(request.0, Some(&headers), None, 0, 0, 0).map_err(trouble)?;
        WinHttpReceiveResponse(request.0, ptr::null_mut()).map_err(trouble)?;
    }
    let status = status(&request)?;
    let header = |name: &str| header(&request, name);
    match status {
        200 | 206 => {}
        301 | 302 | 303 | 307 | 308 => {
            let to = header("Location").ok_or(Trouble::NotOurs)?;
            return Ok(Step::Else(to));
        }
        429 | 503 => {
            let wait = header("Retry-After").and_then(|it| it.trim().parse().ok());
            return Err(No::Slower(wait));
        }
        // The piece begins after the end: the file has become shorter.
        416 if ask.same.is_some() => return Err(Trouble::Changed.into()),
        other => return Err(Trouble::Refused(other).into()),
    }
    // A packed answer has other bytes than the file, and pieces of it do not fit.
    let packed = header("Content-Encoding").is_some_and(|it| !it.eq_ignore_ascii_case("identity"));
    if packed {
        return Err(Trouble::NotOurs.into());
    }
    let partial = status == 206;
    let size = if partial {
        let range = header("Content-Range").ok_or(Trouble::NotOurs)?;
        Some(piece(&range, ask.from).ok_or(Trouble::NotOurs)?)
    } else if ask.same.is_some() {
        // It sends the whole file, because it is another one.
        return Err(Trouble::Changed.into());
    } else if ask.from > 0 {
        return Err(Trouble::NotOurs.into());
    } else {
        header("Content-Length").and_then(|it| it.trim().parse().ok())
    };
    // A weak ETag may stay the same for a file with other bytes.
    let strong = header("ETag").filter(|it| it.starts_with('"') && it.len() < 1000);
    let mark = strong.or_else(|| {
        let changed = header("Last-Modified").filter(|it| it.len() < 100)?;
        // The time counts whole seconds. If the file has just changed, it may change again
        // and keep it. The standard for HTTP asks for a minute between the two (RFC 9110,
        // 8.8.2.2).
        let old = time(&header("Date")?)? - time(&changed)? >= 60;
        old.then_some(changed)
    });
    let expected = ask.same.map(|it| (it.size, it.mark.as_str()));
    if let Some((of, by)) = expected
        && (size != Some(of) || mark.as_deref().is_some_and(|mark| mark != by))
    {
        return Err(Trouble::Changed.into());
    }
    Ok(Step::Here(Box::new(Answer {
        url: url.to_owned(),
        protocol: used(&request),
        partial,
        size,
        is_page: header("Content-Type")
            .is_some_and(|it| it.trim().to_ascii_lowercase().starts_with("text/html")),
        mark,
        request,
        _connection: connection,
        _session: session,
    })))
}

/// Seconds, from a time as servers write it.
fn time(text: &str) -> Option<i64> {
    let (mut parts, mut ticks) = (SYSTEMTIME::default(), FILETIME::default());
    // SAFETY: The text ends with a zero, and both structures outlive the calls.
    unsafe {
        WinHttpTimeToSystemTime(&HSTRING::from(text), &mut parts).ok()?;
        SystemTimeToFileTime(&parts, &mut ticks).ok()?;
    }
    let ticks = i64::from(ticks.dwHighDateTime) << 32 | i64::from(ticks.dwLowDateTime);
    Some(ticks / 10_000_000)
}

fn status(request: &Handle) -> Result<u32, Trouble> {
    let (mut value, mut size) = (0u32, size_of::<u32>() as u32);
    let what = WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER;
    let out = Some((&raw mut value).cast());
    // SAFETY: An answered request, and a buffer of the stated size.
    unsafe {
        WinHttpQueryHeaders(request.0, what, None, out, &mut size, ptr::null_mut())
            .map_err(trouble)?;
    }
    Ok(value)
}

fn header(request: &Handle, name: &str) -> Option<String> {
    let name = HSTRING::from(name);
    let mut text = vec![0u16; 8192];
    let mut size = (text.len() * 2) as u32;
    let out = Some(text.as_mut_ptr().cast());
    // SAFETY: An answered request, and a buffer of the stated size in bytes.
    unsafe {
        let what = WINHTTP_QUERY_CUSTOM;
        WinHttpQueryHeaders(request.0, what, &name, out, &mut size, ptr::null_mut()).ok()?;
    }
    text.truncate(size as usize / 2);
    String::from_utf16(&text).ok()
}

fn used(request: &Handle) -> Protocol {
    let (mut value, mut size) = (0u32, size_of::<u32>() as u32);
    let out = Some((&raw mut value).cast());
    // SAFETY: An answered request, and a buffer of the stated size.
    let asked =
        unsafe { WinHttpQueryOption(request.0, WINHTTP_OPTION_HTTP_PROTOCOL_USED, out, &mut size) };
    match value {
        WINHTTP_PROTOCOL_FLAG_HTTP3 if asked.is_ok() => Protocol::Three,
        WINHTTP_PROTOCOL_FLAG_HTTP2 if asked.is_ok() => Protocol::Two,
        _ => Protocol::One,
    }
}

impl Answer {
    /// Waits for something and returns how much it is. 0 is the end. With `full` it waits
    /// until the buffer is full or the end has come, which takes far fewer steps.
    pub fn read(&mut self, buffer: &mut [u8], full: bool) -> Result<usize, Trouble> {
        let mut there = 0;
        let mut read = 0;
        // SAFETY: The request belongs to this value, and the buffer has the stated size.
        unsafe {
            let mut size = buffer.len() as u32;
            if !full {
                WinHttpQueryDataAvailable(self.request.0, &mut there).map_err(trouble)?;
                if there == 0 {
                    return Ok(0);
                }
                size = size.min(there);
            }
            WinHttpReadData(self.request.0, buffer.as_mut_ptr().cast(), size, &mut read)
                .map_err(trouble)?;
        }
        Ok(read as usize)
    }
}

/// For the fuzzer, see `fuzz/README.md`. Not in any normal build.
#[cfg(fuzzing)]
pub fn fuzz(text: &str) {
    let (one, two) = text.split_once('\n').unwrap_or((text, ""));
    let _ = (split(one), piece(one, 0), piece(one, 1 << 40), time(one));
    if let Some(to) = follow(one, two) {
        assert!(split(&to).is_some(), "it leads to nowhere");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_are_taken_apart() {
        for (url, expected) in [
            (
                "https://a.example/x?y#z",
                Some(("a.example", 443, true, "/x?y")),
            ),
            ("HTTP://a.example:81", Some(("a.example", 81, false, ""))),
            ("https://a.example?q", Some(("a.example", 443, true, "?q"))),
            ("https://[::1]:8/x", Some(("[::1]", 8, true, "/x"))),
            ("https://[::1]/x", Some(("[::1]", 443, true, "/x"))),
            ("https://me:word@a.example/", None),
            ("file:///c:/x", None),
            ("https:///x", None),
            ("https://a.example:99999/", None),
        ] {
            assert_eq!(split(url), expected, "{url}");
        }
    }

    #[test]
    fn a_redirect_never_leaves_encryption() {
        let from = "https://a.example:8443/one/two?x";
        for (to, expected) in [
            ("https://b.example/f", Some("https://b.example/f")),
            ("//b.example/f", Some("https://b.example/f")),
            ("/f?u=http://c", Some("https://a.example:8443/f?u=http://c")),
            ("f", Some("https://a.example:8443/one/f")),
            ("http://b.example/f", None),
            ("ftp://b.example/f", None),
            ("https://me@b.example/f", None),
            ("https://b.example/\r\nCookie: x", None),
        ] {
            assert_eq!(follow(from, to).as_deref(), expected, "{to}");
        }
        assert!(follow("http://a.example/", "https://a.example/").is_some());
        assert_eq!(
            follow("http://a.example", "f").unwrap(),
            "http://a.example/f"
        );
    }

    #[test]
    fn a_piece_must_be_the_one_that_was_asked_for() {
        assert_eq!(piece("bytes 5-9/20", 5), Some(20));
        for bad in [
            "bytes 6-9/20",
            "bytes 5-20/20",
            "bytes 5-4/20",
            "bytes 5-9/*",
            "5-9/20",
            "",
        ] {
            assert_eq!(piece(bad, 5), None, "{bad}");
        }
    }

    fn handles() -> u32 {
        use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessHandleCount};
        let mut count = 0;
        // SAFETY: The handle of this process is always there, and the pointer is valid.
        unsafe { GetProcessHandleCount(GetCurrentProcess(), &mut count) }.expect("a count");
        count
    }

    #[test]
    fn a_private_window_shares_no_session() {
        // A name that no other test uses.
        let name = "for the private test";
        let free = || {
            let free = FREE.lock().unwrap_or_else(PoisonError::into_inner);
            free.iter().filter(|(agent, _)| agent == name).count()
        };
        drop(Session::new(name, false).expect("a session"));
        assert_eq!(free(), 1);
        let private = Session::new(name, true).expect("a session");
        assert_eq!(free(), 1, "it took one that was used before");
        drop(private);
        assert_eq!(free(), 1, "it left one behind");
        drop(Session::new(name, false).expect("a session"));
        assert_eq!(free(), 1, "it was not used again");
    }

    #[test]
    fn a_request_leaves_no_handle_behind() {
        use std::io::{Read, Write};
        let server = std::net::TcpListener::bind("127.0.0.1:0").expect("a port");
        let url = format!("http://{}/a", server.local_addr().expect("its address"));
        std::thread::spawn(move || {
            for mut visitor in server.incoming().flatten() {
                let _ = visitor.read(&mut [0; 2048]);
                let _ = visitor.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 4\r\n\r\ndash");
            }
        });
        let ask = |count| {
            for _ in 0..count {
                let ask = Ask {
                    url: &url,
                    agent: "test",
                    referrer: "",
                    cookies: &|_| String::new(),
                    allows: &|_| true,
                    from: 0,
                    to: None,
                    same: None,
                    best: Protocol::One,
                    private: false,
                };
                let mut answer = get(&ask).unwrap_or_else(|_| panic!("no answer"));
                let mut four = [0; 4];
                assert_eq!(answer.read(&mut four, true), Ok(4));
            }
        };
        ask(20);
        let before = handles();
        ask(200);
        let more = handles().saturating_sub(before);
        // Other tests run at the same time and have a few of their own.
        assert!(more < 100, "{more} more handles after 200 requests");
    }
}
