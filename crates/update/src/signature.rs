//! ECDSA with P-256 and SHA-256, as Windows itself brings it.

use windows::Win32::Security::Cryptography::{
    BCRYPT_ECCKEY_BLOB, BCRYPT_ECCPUBLIC_BLOB, BCRYPT_ECDSA_P256_ALG_HANDLE,
    BCRYPT_ECDSA_PUBLIC_P256_MAGIC, BCRYPT_FLAGS, BCRYPT_KEY_HANDLE, BCRYPT_SHA256_ALG_HANDLE,
    BCryptDestroyKey, BCryptHash, BCryptImportKeyPair, BCryptVerifySignature,
};

/// The two halves of a point on the curve, one after the other.
pub type Key = [u8; 64];
pub type Signature = [u8; 64];

/// `None` if Windows cannot, and then nothing is accepted.
pub fn hash(data: &[u8]) -> Option<[u8; 32]> {
    let mut hash = [0; 32];
    // SAFETY: Windows' own handle for SHA-256, and a buffer of its size.
    let status = unsafe { BCryptHash(BCRYPT_SHA256_ALG_HANDLE, None, data, &mut hash) };
    status.is_ok().then_some(hash)
}

struct Handle(BCRYPT_KEY_HANDLE);

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: Made by Windows and closed once.
        let _ = unsafe { BCryptDestroyKey(self.0) };
    }
}

/// The form in which Windows takes a key: a head, and then its numbers.
fn blob(magic: u32, numbers: &[u8]) -> Vec<u8> {
    let head = BCRYPT_ECCKEY_BLOB {
        dwMagic: magic,
        cbKey: 32,
    };
    let mut blob = Vec::with_capacity(size_of_val(&head) + numbers.len());
    blob.extend(head.dwMagic.to_le_bytes());
    blob.extend(head.cbKey.to_le_bytes());
    blob.extend(numbers);
    blob
}

pub fn is_signed(data: &[u8], signature: &Signature, key: &Key) -> bool {
    let Some(hash) = hash(data) else { return false };
    let blob = blob(BCRYPT_ECDSA_PUBLIC_P256_MAGIC, key);
    let mut handle = BCRYPT_KEY_HANDLE::default();
    // SAFETY: Windows gets each length with its buffer. It checks that the point is on the curve.
    unsafe {
        let read = BCryptImportKeyPair(
            BCRYPT_ECDSA_P256_ALG_HANDLE,
            None,
            BCRYPT_ECCPUBLIC_BLOB,
            &mut handle,
            &blob,
            0,
        );
        if read.is_err() {
            return false;
        }
        let handle = Handle(handle);
        BCryptVerifySignature(handle.0, None, &hash, signature, BCRYPT_FLAGS(0)).is_ok()
    }
}

/// `secret` is a key as `keys::make` gives it: the public halves and then the secret number.
#[cfg(feature = "sign")]
pub fn sign(data: &[u8], secret: &[u8; 96]) -> Option<Signature> {
    use windows::Win32::Security::Cryptography::{
        BCRYPT_ECCPRIVATE_BLOB, BCRYPT_ECDSA_PRIVATE_P256_MAGIC, BCryptSignHash,
    };

    let hash = hash(data)?;
    let blob = blob(BCRYPT_ECDSA_PRIVATE_P256_MAGIC, secret);
    let (mut handle, mut signature, mut size) = (BCRYPT_KEY_HANDLE::default(), [0; 64], 0);
    // SAFETY: As in `is_signed`.
    unsafe {
        BCryptImportKeyPair(
            BCRYPT_ECDSA_P256_ALG_HANDLE,
            None,
            BCRYPT_ECCPRIVATE_BLOB,
            &mut handle,
            &blob,
            0,
        )
        .ok()
        .ok()?;
        let handle = Handle(handle);
        BCryptSignHash(
            handle.0,
            None,
            &hash,
            Some(&mut signature),
            &mut size,
            BCRYPT_FLAGS(0),
        )
        .ok()
        .ok()?;
    }
    (size == 64).then_some(signature)
}
