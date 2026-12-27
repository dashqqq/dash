//! What a film consists of, however it was packed.

use std::io;

/// Steps of 100 nanoseconds, as Windows counts.
pub const SECOND: i64 = 10_000_000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Frame {
    /// When it is shown, and when it must be decoded. Later pictures can come first.
    pub time: i64,
    pub decode: i64,
    pub long: i64,
    /// Can be shown without the ones before.
    pub is_key: bool,
    /// H.264 with a start code before each part, or bare AAC.
    pub bytes: Vec<u8>,
}

/// What a decoder must know before the first frame. The file says it only once.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Look {
    Picture {
        width: u32,
        height: u32,
        /// The sets of parameters, each after a start code.
        header: Vec<u8>,
    },
    Sound {
        rate: u32,
        channels: u32,
        /// `AudioSpecificConfig` of the AAC standard.
        config: Vec<u8>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    /// It is encrypted, and dash does not touch that.
    Protected,
    /// Not H.264 with AAC, or packed in a way that dash does not know.
    Unknown,
    /// It does not make sense.
    Broken,
    /// The picture or sound changes in between, which one file cannot do.
    Mixed,
    /// This Windows has no media tools, like the N editions.
    NoTools,
    DiskFull,
    File,
}

impl From<io::Error> for Fault {
    fn from(error: io::Error) -> Self {
        match error.kind() {
            io::ErrorKind::UnexpectedEof => Self::Broken,
            io::ErrorKind::StorageFull => Self::DiskFull,
            _ => Self::File,
        }
    }
}

/// One picture or one sound of a film.
pub trait Source {
    fn look(&self) -> &Look;
    /// `None` after the last one.
    fn next(&mut self) -> Result<Option<Frame>, Fault>;
}

pub fn rate(index: u8) -> Option<u32> {
    const RATES: [u32; 13] = [
        96_000, 88_200, 64_000, 48_000, 44_100, 32_000, 24_000, 22_050, 16_000, 12_000, 11_025,
        8_000, 7_350,
    ];
    RATES.get(usize::from(index)).copied()
}

/// Reads numbers bit by bit, as H.264 packs them. Everything after the end is an error.
struct Bits<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl Bits<'_> {
    fn take(&mut self, count: u32) -> Option<u32> {
        (0..count).try_fold(0u32, |value, _| {
            let byte = self.bytes.get(self.at / 8)?;
            let bit = byte >> (7 - self.at % 8) & 1;
            self.at += 1;
            Some(value << 1 | u32::from(bit))
        })
    }

    /// The numbers of variable length in the standard, "ue(v)".
    fn number(&mut self) -> Option<u32> {
        let mut zeros = 0;
        while self.take(1)? == 0 {
            zeros += 1;
            if zeros > 31 {
                return None;
            }
        }
        (1u32 << zeros)
            .checked_add(self.take(zeros)?)?
            .checked_sub(1)
    }

    /// The same with a sign, "se(v)". Only its length matters here.
    fn signed(&mut self) -> Option<()> {
        self.number().map(|_| ())
    }
}

/// The size of the picture, from a set of parameters without its start code.
pub fn size(set: &[u8]) -> Option<(u32, u32)> {
    // Bytes that only keep start codes from appearing by chance.
    let mut bytes = Vec::with_capacity(set.len());
    let mut zeros = 0;
    for &byte in set.get(1..)? {
        if zeros >= 2 && byte == 3 {
            zeros = 0;
            continue;
        }
        zeros = if byte == 0 { zeros + 1 } else { 0 };
        bytes.push(byte);
    }
    let mut bits = Bits {
        bytes: &bytes,
        at: 0,
    };
    let profile = bits.take(8)?;
    bits.take(16)?;
    bits.number()?;
    let mut color = 1;
    if matches!(
        profile,
        100 | 110 | 122 | 244 | 44 | 83 | 86 | 118 | 128 | 138 | 139 | 134 | 135
    ) {
        color = bits.number()?;
        if color == 3 {
            bits.take(1)?;
        }
        bits.number()?;
        bits.number()?;
        bits.take(1)?;
        if bits.take(1)? == 1 {
            // Lists that dash would only skip. Nobody uses them for films on the web.
            return None;
        }
    }
    bits.number()?;
    match bits.number()? {
        0 => {
            bits.number()?;
        }
        1 => {
            bits.take(1)?;
            bits.signed()?;
            bits.signed()?;
            for _ in 0..bits.number()?.min(255) {
                bits.signed()?;
            }
        }
        _ => {}
    }
    bits.number()?;
    bits.take(1)?;
    let wide = bits.number()?.checked_add(1)?.checked_mul(16)?;
    let units = bits.number()?.checked_add(1)?;
    let whole = bits.take(1)?;
    let high = units.checked_mul(16)?.checked_mul(2 - whole)?;
    if whole == 0 {
        bits.take(1)?;
    }
    bits.take(1)?;
    let (mut less_wide, mut less_high) = (0, 0);
    if bits.take(1)? == 1 {
        let mut edge = || bits.number();
        let (left, right, top, bottom) = (edge()?, edge()?, edge()?, edge()?);
        let across = if color == 1 || color == 2 { 2 } else { 1 };
        let down = if color == 1 { 2 } else { 1 } * (2 - whole);
        less_wide = left.checked_add(right)?.checked_mul(across)?;
        less_high = top.checked_add(bottom)?.checked_mul(down)?;
    }
    let (wide, high) = (wide.checked_sub(less_wide)?, high.checked_sub(less_high)?);
    (wide > 0 && high > 0 && wide <= 16_384 && high <= 16_384).then_some((wide, high))
}

/// The parts of a frame, without their start codes.
pub fn parts(frame: &[u8]) -> impl Iterator<Item = &[u8]> {
    let mut rest = after_code(frame);
    std::iter::from_fn(move || {
        let from = rest?;
        let end = from.windows(3).position(|it| it == [0, 0, 1]);
        let part = &from[..end.unwrap_or(from.len())];
        rest = end.map(|end| &from[end + 3..]);
        // Zeros between two parts belong to none.
        let zeros = part.iter().rev().take_while(|&&it| it == 0).count();
        Some(&part[..part.len() - zeros])
    })
    .filter(|part| !part.is_empty())
}

fn after_code(bytes: &[u8]) -> Option<&[u8]> {
    let at = bytes.windows(3).position(|it| it == [0, 0, 1])?;
    Some(&bytes[at + 3..])
}

pub const CODE: [u8; 4] = [0, 0, 0, 1];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_size_of_a_picture_is_read() {
        // 640 × 360, made by the encoder of Windows.
        let set = [
            0x67, 0x4d, 0x40, 0x1e, 0x96, 0x56, 0x05, 0x01, 0x7f, 0xcb, 0x08, 0, 0, 3, 0, 8, 0, 0,
            3, 1, 0xe0, 0x6d, 4, 0x42, 0x29, 0xc0,
        ];
        assert_eq!(size(&set), Some((640, 360)));
        // The size ends in the tenth byte. Every shorter piece is an error, not a crash.
        for end in 0..10 {
            assert_eq!(size(&set[..end]), None, "{end}");
        }
        assert_eq!(size(&[0; 200]), None);
    }

    #[test]
    fn a_frame_is_taken_apart() {
        let frame = [0, 0, 0, 1, 9, 0x10, 0, 0, 1, 0x67, 5, 0, 0, 0, 1, 0x65, 7];
        let found: Vec<_> = parts(&frame).collect();
        assert_eq!(found, [&[9, 0x10][..], &[0x67, 5], &[0x65, 7]]);
        assert_eq!(parts(&[1, 2, 3]).count(), 0);
    }
}
