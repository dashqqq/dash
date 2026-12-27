//! Microsoft WebView2, which shows the pages. Windows 11 has it, and most of Windows 10. Where it is
//! missing, Microsoft's own small installer gets it, for this account only.

use std::{
    ffi::c_void,
    fs, io,
    os::windows::{fs::OpenOptionsExt, io::AsRawHandle, process::CommandExt},
    path::Path,
    process::Command,
};

use windows::{
    Win32::{
        Foundation::{HANDLE, HWND},
        Networking::WinHttp::{
            URL_COMPONENTS, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_FLAG_SECURE,
            WINHTTP_INTERNET_SCHEME_HTTPS, WINHTTP_OPEN_REQUEST_FLAGS,
            WINHTTP_QUERY_CONTENT_LENGTH, WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_STATUS_CODE,
            WinHttpCloseHandle, WinHttpConnect, WinHttpCrackUrl, WinHttpOpen, WinHttpOpenRequest,
            WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest,
        },
        Security::{
            Cryptography::{CERT_NAME_ATTR_TYPE, CertGetNameStringW, szOID_ORGANIZATION_NAME},
            WinTrust::{
                WINTRUST_ACTION_GENERIC_VERIFY_V2, WINTRUST_DATA, WINTRUST_DATA_0,
                WINTRUST_FILE_INFO, WTD_CHOICE_FILE, WTD_REVOKE_NONE, WTD_STATEACTION_CLOSE,
                WTD_STATEACTION_VERIFY, WTD_UI_NONE, WTHelperGetProvCertFromChain,
                WTHelperGetProvSignerFromChain, WTHelperProvDataFromStateData, WinVerifyTrust,
            },
        },
    },
    core::{HSTRING, PCWSTR, w},
};
use winreg::{
    RegKey,
    enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE},
};

/// Always the newest, from Microsoft: the link behind "Get the Link" on `PAGE`.
pub const INSTALLER: &str = "https://go.microsoft.com/fwlink/p/?LinkId=2124703";
/// For those who want to get it themselves.
pub const PAGE: &str = "https://developer.microsoft.com/microsoft-edge/webview2/";

/// Whether it is there, where Microsoft says to look for it.
pub fn is_there() -> bool {
    const CLIENT: &str = r"Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}";
    let places = [
        (HKEY_LOCAL_MACHINE, r"SOFTWARE\WOW6432Node\"),
        (HKEY_CURRENT_USER, r"Software\"),
    ];
    places.iter().any(|&(root, start)| {
        RegKey::predef(root)
            .open_subkey(format!("{start}{CLIENT}"))
            .and_then(|client| client.get_value::<String, _>("pv"))
            .is_ok_and(|version| !version.is_empty() && version != "0.0.0.0")
    })
}

/// Fetches Microsoft's installer into a folder of its own, and starts it only if Microsoft has signed
/// it. `progress` gets thousandths, then nothing while the installer works.
pub fn get(address: &str, progress: &dyn Fn(Option<u32>)) -> Result<(), String> {
    let folder = std::env::temp_dir().join(format!("dash-webview2-{}", std::process::id()));
    fs::create_dir(&folder).map_err(|error| format!("Windows says: {error}"))?;
    let file = folder.join("MicrosoftEdgeWebview2Setup.exe");
    let done = fetch(address, &file, progress).and_then(|()| {
        // Nobody can change it between the look at its signature and its start.
        let held = fs::OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(&file)
            .map_err(|error| format!("Windows says: {error}"))?;
        if !is_from_microsoft(&file, &held) {
            return Err("What arrived is not signed by Microsoft, so it was not started.".into());
        }
        progress(None);
        const NO_WINDOW: u32 = 0x0800_0000;
        let code = Command::new(&file)
            .args(["/silent", "/install"])
            .creation_flags(NO_WINDOW)
            .status()
            .map_err(|error| format!("Windows says: {error}"))?;
        if is_there() {
            Ok(())
        } else {
            let code = code.code().unwrap_or_default();
            Err(format!(
                "Microsoft's installer did not finish (code {code:#x})."
            ))
        }
    });
    let _ = fs::remove_dir_all(&folder);
    done
}

struct Handle(*mut c_void);

impl Drop for Handle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: Made by WinHttp and closed once.
            let _ = unsafe { WinHttpCloseHandle(self.0) };
        }
    }
}

impl Handle {
    fn new(handle: *mut c_void) -> io::Result<Self> {
        if handle.is_null() {
            Err(io::Error::last_os_error())
        } else {
            Ok(Self(handle))
        }
    }
}

fn fetch(address: &str, file: &Path, progress: &dyn Fn(Option<u32>)) -> Result<(), String> {
    /// Microsoft's is about 2 MB.
    const MOST: u64 = 64 << 20;
    let offline = "Microsoft's server can't be reached. Is this PC online?".to_owned();
    let (answer, size) = ask(address).map_err(|_| offline.clone())?;
    let mut target = fs::File::create(file).map_err(|error| format!("Windows says: {error}"))?;
    let mut data = vec![0_u8; 64 << 10];
    let mut done = 0_u64;
    progress(Some(0));
    loop {
        let mut count = 0;
        // SAFETY: The buffer is as long as it is said to be.
        let read = unsafe {
            WinHttpReadData(
                answer.last().map_or(std::ptr::null_mut(), |it| it.0),
                data.as_mut_ptr().cast(),
                data.len() as u32,
                &raw mut count,
            )
        };
        read.map_err(|_| "The connection broke off.".to_owned())?;
        if count == 0 {
            break;
        }
        done += u64::from(count);
        if done > MOST {
            return Err("What arrived is not Microsoft's installer.".into());
        }
        io::Write::write_all(&mut target, &data[..count as usize])
            .map_err(|error| format!("Windows says: {error}"))?;
        if size > 0 {
            progress(Some((done * 1000 / u64::from(size)).min(1000) as u32));
        }
    }
    if size > 0 && done != u64::from(size) {
        return Err("The connection broke off.".into());
    }
    Ok(())
}

/// Asks for a file. The handles belong together: the last one is the answer.
fn ask(address: &str) -> windows::core::Result<(Vec<Handle>, u32)> {
    let wide: Vec<u16> = address.encode_utf16().collect();
    let mut parts = URL_COMPONENTS {
        dwStructSize: size_of::<URL_COMPONENTS>() as u32,
        dwHostNameLength: u32::MAX,
        dwUrlPathLength: u32::MAX,
        dwExtraInfoLength: u32::MAX,
        ..Default::default()
    };
    // SAFETY: The parts point into `wide`, which outlives them. Every handle is checked and closed.
    unsafe {
        WinHttpCrackUrl(&wide, 0, &raw mut parts)?;
        let text = |start: windows::core::PWSTR, count: u32| {
            HSTRING::from_wide(std::slice::from_raw_parts(start.0, count as usize))
        };
        let host = text(parts.lpszHostName, parts.dwHostNameLength);
        let path = text(
            parts.lpszUrlPath,
            parts.dwUrlPathLength + parts.dwExtraInfoLength,
        );
        let program = Handle::new(WinHttpOpen(
            w!("dash-setup"),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        ))?;
        let server = Handle::new(WinHttpConnect(program.0, &host, parts.nPort, 0))?;
        let secure = if parts.nScheme == WINHTTP_INTERNET_SCHEME_HTTPS {
            WINHTTP_FLAG_SECURE
        } else {
            WINHTTP_OPEN_REQUEST_FLAGS(0)
        };
        let request = Handle::new(WinHttpOpenRequest(
            server.0,
            w!("GET"),
            &path,
            PCWSTR::null(),
            PCWSTR::null(),
            std::ptr::null(),
            secure,
        ))?;
        WinHttpSendRequest(request.0, None, None, 0, 0, 0)?;
        WinHttpReceiveResponse(request.0, std::ptr::null_mut())?;
        let number = |what: u32| {
            let (mut value, mut size) = (0_u32, 4_u32);
            WinHttpQueryHeaders(
                request.0,
                what | WINHTTP_QUERY_FLAG_NUMBER,
                PCWSTR::null(),
                Some((&raw mut value).cast()),
                &raw mut size,
                std::ptr::null_mut(),
            )
            .map(|()| value)
        };
        if number(WINHTTP_QUERY_STATUS_CODE)? != 200 {
            return Err(windows::core::Error::from_hresult(
                windows::Win32::Foundation::E_FAIL,
            ));
        }
        let size = number(WINHTTP_QUERY_CONTENT_LENGTH).unwrap_or_default();
        Ok((vec![program, server, request], size))
    }
}

/// Whether Windows trusts its signature, and the signature is Microsoft's.
pub fn is_from_microsoft(file: &Path, held: &fs::File) -> bool {
    let name = HSTRING::from(file);
    let mut info = WINTRUST_FILE_INFO {
        cbStruct: size_of::<WINTRUST_FILE_INFO>() as u32,
        pcwszFilePath: PCWSTR(name.as_ptr()),
        hFile: HANDLE(held.as_raw_handle()),
        ..Default::default()
    };
    let mut data = WINTRUST_DATA {
        cbStruct: size_of::<WINTRUST_DATA>() as u32,
        dwUIChoice: WTD_UI_NONE,
        fdwRevocationChecks: WTD_REVOKE_NONE,
        dwUnionChoice: WTD_CHOICE_FILE,
        Anonymous: WINTRUST_DATA_0 {
            pFile: &raw mut info,
        },
        dwStateAction: WTD_STATEACTION_VERIFY,
        ..Default::default()
    };
    let mut action = WINTRUST_ACTION_GENERIC_VERIFY_V2;
    // SAFETY: Everything that is pointed to outlives both calls. What the first one made is used
    // only before the second one, which gives it back.
    unsafe {
        let trusted = WinVerifyTrust(HWND::default(), &raw mut action, (&raw mut data).cast()) == 0;
        let is_theirs = trusted && {
            let state = WTHelperProvDataFromStateData(data.hWVTStateData);
            let signer = WTHelperGetProvSignerFromChain(state, 0, false, 0);
            let certificate = if signer.is_null() {
                std::ptr::null_mut()
            } else {
                WTHelperGetProvCertFromChain(signer, 0)
            };
            !certificate.is_null() && {
                let mut text = [0; 128];
                let count = CertGetNameStringW(
                    (*certificate).pCert,
                    CERT_NAME_ATTR_TYPE,
                    0,
                    Some(szOID_ORGANIZATION_NAME.0.cast()),
                    Some(&mut text),
                );
                let count = (count.max(1) - 1) as usize;
                String::from_utf16_lossy(&text[..count]) == "Microsoft Corporation"
            }
        };
        data.dwStateAction = WTD_STATEACTION_CLOSE;
        WinVerifyTrust(HWND::default(), &raw mut action, (&raw mut data).cast());
        is_theirs
    }
}

/// Where the files of a signed Microsoft program are, for the tests.
#[cfg(test)]
fn signed() -> Option<std::path::PathBuf> {
    let base = std::path::PathBuf::from(std::env::var_os("ProgramFiles(x86)")?);
    let inside = fs::read_dir(base.join(r"Microsoft\EdgeWebView\Application")).ok()?;
    let mut all = inside
        .flatten()
        .map(|it| it.path().join("msedgewebview2.exe"));
    all.find(|it| it.is_file())
}

#[cfg(test)]
mod tests {
    use std::{
        io::{Read, Write},
        net::TcpListener,
        sync::Mutex,
        thread,
    };

    use super::*;

    #[test]
    fn only_microsofts_signature_counts() {
        let look = |file: &Path| is_from_microsoft(file, &fs::File::open(file).unwrap());
        if let Some(theirs) = signed() {
            assert!(look(&theirs));
        }
        assert!(!look(&std::env::current_exe().unwrap()));
    }

    /// Serves one answer.
    fn serve(answer: Vec<u8>) -> String {
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}/a?b=c", server.local_addr().unwrap());
        thread::spawn(move || {
            let (mut line, _) = server.accept().unwrap();
            let _ = line.read(&mut [0; 4096]);
            let _ = line.write_all(&answer);
        });
        address
    }

    #[test]
    fn a_program_of_somebody_else_is_not_started() {
        let body = fs::read(std::env::current_exe().unwrap()).unwrap();
        let mut answer =
            format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n", body.len()).into_bytes();
        answer.extend(body);
        let seen = Mutex::new(Vec::new());
        let error = get(&serve(answer), &|it| seen.lock().unwrap().push(it)).unwrap_err();
        assert!(error.contains("not signed by Microsoft"), "{error}");
        let seen = seen.into_inner().unwrap();
        assert!(seen.is_sorted() && seen.last() == Some(&Some(1000)));
        let left = std::env::temp_dir().join(format!("dash-webview2-{}", std::process::id()));
        assert!(!left.exists());
    }

    #[test]
    fn half_a_file_and_no_file_are_errors() {
        let folder = std::env::temp_dir().join(format!("dash-setup-fetch-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        for answer in [
            "HTTP/1.1 200 OK\r\nContent-Length: 99\r\n\r\nhalf",
            "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n",
        ] {
            let done = fetch(&serve(answer.into()), &folder.join("a"), &|_| {});
            assert!(done.is_err());
        }
        fs::remove_dir_all(folder).unwrap();
    }
}
