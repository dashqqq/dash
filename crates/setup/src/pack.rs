//! Makes files small and whole again, with what Windows itself brings (LZMS). `build.rs` uses this
//! file too.

use windows::Win32::{
    Security::Cryptography::{BCRYPT_SHA256_ALG_HANDLE, BCryptHash},
    Storage::Compression::{
        COMPRESS_ALGORITHM_LZMS, COMPRESSOR_HANDLE, CloseCompressor, CloseDecompressor, Compress,
        CreateCompressor, CreateDecompressor, DECOMPRESSOR_HANDLE, Decompress,
    },
};
use windows::core::Result;

/// Each part of a file is packed for itself, so that there is something to show and to stop.
pub const PART: usize = 4 << 20;

pub struct Packed {
    pub name: &'static str,
    pub size: usize,
    pub hash: [u8; 32],
    pub parts: &'static [&'static [u8]],
}

pub fn hash(data: &[u8]) -> [u8; 32] {
    let mut hash = [0; 32];
    // SAFETY: Windows' own handle for SHA-256, and a buffer of its size.
    let status = unsafe { BCryptHash(BCRYPT_SHA256_ALG_HANDLE, None, data, &mut hash) };
    // Then nothing matches it.
    if status.is_ok() { hash } else { [0; 32] }
}

#[allow(dead_code, reason = "only build.rs and the tests pack")]
pub fn pack(data: &[u8]) -> Result<Vec<u8>> {
    let mut handle = COMPRESSOR_HANDLE::default();
    let mut small = vec![0; data.len() + 4096];
    let mut size = 0;
    // SAFETY: Both buffers are as long as they are said to be, and the handle is closed once.
    unsafe {
        CreateCompressor(COMPRESS_ALGORITHM_LZMS, None, &raw mut handle)?;
        let done = Compress(
            handle,
            Some(data.as_ptr().cast()),
            data.len(),
            Some(small.as_mut_ptr().cast()),
            small.len(),
            &raw mut size,
        );
        CloseCompressor(handle)?;
        done?;
    }
    small.truncate(size);
    Ok(small)
}

#[allow(dead_code, reason = "build.rs only packs")]
pub fn unpack(part: &[u8]) -> Result<Vec<u8>> {
    let mut handle = DECOMPRESSOR_HANDLE::default();
    let mut data = vec![0; PART];
    let mut size = 0;
    // SAFETY: As in `pack`. No part is larger than PART; a larger one is an error.
    unsafe {
        CreateDecompressor(COMPRESS_ALGORITHM_LZMS, None, &raw mut handle)?;
        let done = Decompress(
            handle,
            Some(part.as_ptr().cast()),
            part.len(),
            Some(data.as_mut_ptr().cast()),
            data.len(),
            Some(&raw mut size),
        );
        CloseDecompressor(handle)?;
        done?;
    }
    data.truncate(size);
    Ok(data)
}
