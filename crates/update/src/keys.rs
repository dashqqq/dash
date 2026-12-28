//! Whose word counts.

use crate::{Key, unhex};

/// The public halves, one in each line. `scripts/update-key.ps1` prints such a line. The secret
/// half never comes near this project.
const TRUSTED: &str = include_str!("../trusted-keys.txt");

/// Stands in front of the key that everybody can sign with, because it is only for tests.
const FOR_TESTS: &str = "test ";

/// Empty if a line is not a key: then no update is accepted at all.
pub fn trusted() -> Vec<Key> {
    let lines = TRUSTED.lines().map(str::trim);
    let lines = lines.filter(|line| !line.is_empty() && !line.starts_with('#'));
    let keys = lines.map(|line| unhex(line.strip_prefix(FOR_TESTS).unwrap_or(line)));
    keys.collect::<Option<_>>().unwrap_or_default()
}

/// Whether anybody could sign an update for this build. It must not be published.
pub fn has_test_key() -> bool {
    let mut lines = TRUSTED.lines();
    lines.any(|line| line.trim().starts_with(FOR_TESTS))
}

/// A new key: the public one, and the same with its secret number behind it.
#[cfg(feature = "sign")]
pub fn make() -> Option<(Key, [u8; 96])> {
    use windows::Win32::Security::Cryptography::{
        BCRYPT_ECCPRIVATE_BLOB, BCRYPT_ECDSA_P256_ALG_HANDLE, BCRYPT_KEY_HANDLE, BCryptDestroyKey,
        BCryptExportKey, BCryptFinalizeKeyPair, BCryptGenerateKeyPair,
    };

    let mut handle = BCRYPT_KEY_HANDLE::default();
    let (mut blob, mut size) = ([0; 104], 0);
    // SAFETY: Valid out pointers and lengths. The handle is closed once.
    let made = unsafe {
        BCryptGenerateKeyPair(BCRYPT_ECDSA_P256_ALG_HANDLE, &mut handle, 256, 0)
            .ok()
            .ok()?;
        let made = BCryptFinalizeKeyPair(handle, 0).ok().and_then(|()| {
            BCryptExportKey(
                handle,
                None,
                BCRYPT_ECCPRIVATE_BLOB,
                Some(&mut blob),
                &mut size,
                0,
            )
            .ok()
        });
        let _ = BCryptDestroyKey(handle);
        made
    };
    made.ok()?;
    let secret: [u8; 96] = blob[8..].try_into().ok()?;
    Some((secret[..64].try_into().ok()?, secret))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_keys_in_this_build_can_be_read() {
        assert!(!trusted().is_empty());
        assert_eq!(has_test_key(), TRUSTED.contains("\ntest "));
    }
}
