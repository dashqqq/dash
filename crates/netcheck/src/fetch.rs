//! Downloads one file, for the one thing that dash fetches itself: the ad blocker, after a
//! click. No cookies and no sign-in. A redirect may not leave encryption.

use std::ptr;

use windows::{
    Win32::Networking::WinHttp::{
        WINHTTP_AUTOLOGON_SECURITY_LEVEL_HIGH, WINHTTP_DISABLE_AUTHENTICATION,
        WINHTTP_DISABLE_COOKIES, WINHTTP_FLAG_SECURE, WINHTTP_OPEN_REQUEST_FLAGS,
        WINHTTP_OPTION_AUTOLOGON_POLICY, WINHTTP_OPTION_DISABLE_FEATURE,
        WINHTTP_OPTION_REDIRECT_POLICY, WINHTTP_OPTION_REDIRECT_POLICY_DISALLOW_HTTPS_TO_HTTP,
        WINHTTP_QUERY_CONTENT_LENGTH, WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_STATUS_CODE,
        WinHttpConnect, WinHttpOpenRequest, WinHttpQueryHeaders, WinHttpReadData,
        WinHttpReceiveResponse, WinHttpSendRequest, WinHttpSetOption, WinHttpSetTimeouts,
    },
    core::{HSTRING, PCWSTR, w},
};

use crate::{
    Target,
    http::{Failure, Handle, last, session},
};

/// For each step, such as waiting for the next part.
const LIMIT: i32 = 20_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trouble {
    /// No connection, or it broke.
    Connection,
    /// The server answered with something else than the file.
    Answer(u32),
    TooLarge,
    Stopped,
}

impl From<Failure> for Trouble {
    fn from(_: Failure) -> Self {
        Self::Connection
    }
}

/// `tell` gets how many bytes are there and how many there will be, if the server says so.
/// It ends the download by returning `false`.
pub fn fetch(
    url: &str,
    largest: usize,
    mut tell: impl FnMut(usize, Option<usize>) -> bool,
) -> Result<Vec<u8>, Trouble> {
    let target = Target::of(url).ok_or(Trouble::Connection)?;
    let rest = url.split_once("://").map_or("", |(_, rest)| rest);
    let path = rest.find('/').map_or("/", |at| &rest[at..]);
    let (host, path) = (HSTRING::from(&target.host), HSTRING::from(path));
    let secure = match target.secure {
        true => WINHTTP_FLAG_SECURE,
        false => WINHTTP_OPEN_REQUEST_FLAGS(0),
    };
    let failed = |error| Trouble::from(last(error, 0));
    let none = PCWSTR::null();
    // SAFETY: The strings end with a zero and live until the end. The handles are used by
    // this thread only and close at the end. Buffers have the stated sizes. Everything is
    // synchronous.
    unsafe {
        let connection = Handle::new(WinHttpConnect(session()?, &host, target.port, 0))?;
        let request = Handle::new(WinHttpOpenRequest(
            connection.0,
            w!("GET"),
            &path,
            none,
            none,
            ptr::null(),
            secure,
        ))?;
        WinHttpSetTimeouts(request.0, LIMIT, LIMIT, LIMIT, LIMIT).map_err(failed)?;
        for (option, value) in [
            (
                WINHTTP_OPTION_DISABLE_FEATURE,
                WINHTTP_DISABLE_COOKIES | WINHTTP_DISABLE_AUTHENTICATION,
            ),
            (
                WINHTTP_OPTION_AUTOLOGON_POLICY,
                WINHTTP_AUTOLOGON_SECURITY_LEVEL_HIGH,
            ),
            (
                WINHTTP_OPTION_REDIRECT_POLICY,
                WINHTTP_OPTION_REDIRECT_POLICY_DISALLOW_HTTPS_TO_HTTP,
            ),
        ] {
            WinHttpSetOption(Some(request.0), option, Some(&value.to_ne_bytes()))
                .map_err(failed)?;
        }
        WinHttpSendRequest(request.0, None, None, 0, 0, 0).map_err(failed)?;
        WinHttpReceiveResponse(request.0, ptr::null_mut()).map_err(failed)?;
        let number = |what: u32| {
            let mut value = 0u32;
            let mut size = size_of::<u32>() as u32;
            WinHttpQueryHeaders(
                request.0,
                what | WINHTTP_QUERY_FLAG_NUMBER,
                none,
                Some((&raw mut value).cast()),
                &mut size,
                ptr::null_mut(),
            )
            .map(|()| value)
        };
        let status = number(WINHTTP_QUERY_STATUS_CODE).map_err(failed)?;
        if status != 200 {
            return Err(Trouble::Answer(status));
        }
        let whole = number(WINHTTP_QUERY_CONTENT_LENGTH)
            .ok()
            .map(|it| it as usize);
        if whole.is_some_and(|it| it > largest) {
            return Err(Trouble::TooLarge);
        }
        let mut content = Vec::with_capacity(whole.unwrap_or(0));
        let mut part = vec![0u8; 64 << 10];
        loop {
            let mut read = 0;
            let size = part.len() as u32;
            WinHttpReadData(request.0, part.as_mut_ptr().cast(), size, &mut read)
                .map_err(failed)?;
            if read == 0 {
                break;
            }
            content.extend_from_slice(&part[..read as usize]);
            if content.len() > largest {
                return Err(Trouble::TooLarge);
            }
            if !tell(content.len(), whole) {
                return Err(Trouble::Stopped);
            }
        }
        // A connection that ends early is not always an error to Windows.
        match whole {
            Some(whole) if whole != content.len() => Err(Trouble::Connection),
            _ => Ok(content),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{
        io::{Read, Write},
        net::TcpListener,
        thread,
    };

    use super::*;

    /// Answers every request with this, and says where it is.
    fn serve(answer: &'static [u8]) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        thread::spawn(move || {
            for mut stream in listener.incoming().flatten() {
                let _ = stream.read(&mut [0; 4096]);
                let _ = stream.write_all(answer);
            }
        });
        format!("http://127.0.0.1:{port}/file")
    }

    #[test]
    fn a_file_arrives_whole_or_not_at_all() {
        let good = serve(b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\nConnection: close\r\n\r\nhello");
        let mut last = (0, None);
        let content = fetch(&good, 100, |there, whole| {
            last = (there, whole);
            true
        });
        assert_eq!(content, Ok(b"hello".to_vec()));
        assert_eq!(last, (5, Some(5)));
        assert_eq!(fetch(&good, 4, |_, _| true), Err(Trouble::TooLarge));
        assert_eq!(fetch(&good, 100, |_, _| false), Err(Trouble::Stopped));
        let cut = serve(b"HTTP/1.1 200 OK\r\nContent-Length: 50\r\nConnection: close\r\n\r\nhello");
        assert_eq!(fetch(&cut, 100, |_, _| true), Err(Trouble::Connection));
        let long = serve(b"HTTP/1.1 200 OK\r\nConnection: close\r\n\r\nhello, this is long");
        assert_eq!(fetch(&long, 9, |_, _| true), Err(Trouble::TooLarge));
        let gone =
            serve(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
        assert_eq!(fetch(&gone, 9, |_, _| true), Err(Trouble::Answer(404)));
    }
}
