//! The two things that Windows does here: encryption for this user, and Windows Hello.

use anyhow::{Context, Result};
use windows::{
    Security::Credentials::UI::{
        UserConsentVerificationResult, UserConsentVerifier, UserConsentVerifierAvailability,
    },
    Win32::{
        Foundation::{HLOCAL, HWND, LocalFree},
        Security::Cryptography::{
            CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
        },
        System::WinRT::IUserConsentVerifierInterop,
    },
    core::{HSTRING, PCWSTR, factory},
};

fn blob(bytes: &[u8]) -> Result<CRYPT_INTEGER_BLOB> {
    Ok(CRYPT_INTEGER_BLOB {
        cbData: bytes.len().try_into().context("too large")?,
        pbData: bytes.as_ptr().cast_mut(),
    })
}

/// Takes over what Windows has put into memory, and clears it there.
fn taken(out: CRYPT_INTEGER_BLOB) -> Vec<u8> {
    // SAFETY: Windows filled `out`, so it points to that many bytes, which nobody else uses.
    let there = unsafe { std::slice::from_raw_parts_mut(out.pbData, out.cbData as usize) };
    let copy = there.to_vec();
    super::wipe(there);
    // SAFETY: The documentation asks the caller to free it like this, and it is not used
    // after this.
    unsafe { LocalFree(Some(HLOCAL(out.pbData.cast()))) };
    copy
}

/// Only this Windows user, on this PC, can read the result.
pub fn protect(plain: &[u8], mark: &[u8]) -> Result<Vec<u8>> {
    let mut out = CRYPT_INTEGER_BLOB::default();
    let (plain, mark) = (blob(plain)?, blob(mark)?);
    // SAFETY: Both inputs live until the end of the call, which does not change them.
    unsafe {
        CryptProtectData(
            &plain,
            PCWSTR::null(),
            Some(&mark),
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut out,
        )?;
    }
    Ok(taken(out))
}

pub fn unprotect(sealed: &[u8], mark: &[u8]) -> Result<Vec<u8>> {
    let mut out = CRYPT_INTEGER_BLOB::default();
    let (sealed, mark) = (blob(sealed)?, blob(mark)?);
    // SAFETY: As in `protect`.
    unsafe {
        CryptUnprotectData(
            &sealed,
            None,
            Some(&mark),
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut out,
        )?;
    }
    Ok(taken(out))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hello {
    Verified,
    Cancelled,
    /// Not set up, or not on this PC.
    Missing,
}

/// Whether Windows Hello is set up. Waits, so not on the thread of the interface.
pub fn can_ask_hello() -> bool {
    let ask = || UserConsentVerifier::CheckAvailabilityAsync()?.join();
    ask().is_ok_and(|it| it == UserConsentVerifierAvailability::Available)
}

/// Asks the user to prove who they are, in front of this window. `window` is the number of
/// a window of this process. Waits for the user, so not on the thread of the interface.
pub fn ask_hello(window: isize, why: &str) -> Hello {
    let ask = || -> windows::core::Result<UserConsentVerificationResult> {
        let verifier = factory::<UserConsentVerifier, IUserConsentVerifierInterop>()?;
        let window = HWND(window as *mut _);
        // SAFETY: Windows checks the handle itself and answers with an error if it is gone.
        let asking: windows_future::IAsyncOperation<UserConsentVerificationResult> =
            unsafe { verifier.RequestVerificationForWindowAsync(window, &HSTRING::from(why))? };
        asking.join()
    };
    match ask() {
        Ok(UserConsentVerificationResult::Verified) => Hello::Verified,
        Ok(
            UserConsentVerificationResult::DeviceNotPresent
            | UserConsentVerificationResult::NotConfiguredForUser
            | UserConsentVerificationResult::DisabledByPolicy,
        )
        | Err(_) => Hello::Missing,
        Ok(_) => Hello::Cancelled,
    }
}
