//! The packed files of Firefox: a mark, the length, and one LZ4 block.

use anyhow::{Context, Result, ensure};

const MARK: &[u8] = b"mozLz40\0";
const LARGEST: usize = 256 << 20;

pub fn unpack(file: &[u8]) -> Result<Vec<u8>> {
    let rest = file.strip_prefix(MARK).context("not packed like this")?;
    let (length, block) = rest.split_first_chunk::<4>().context("too short")?;
    let length = u32::from_le_bytes(*length) as usize;
    ensure!(length <= LARGEST, "too large");
    let out = block_of(block, length)?;
    ensure!(out.len() == length, "wrong length");
    Ok(out)
}

fn block_of(block: &[u8], limit: usize) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    let mut at = 0;
    let next = |at: &mut usize| -> Result<usize> {
        let byte = *block.get(*at).context("ends too early")?;
        *at += 1;
        Ok(byte.into())
    };
    // 15 means that more follows, and 255 that even more does.
    let long = |start: usize, at: &mut usize| -> Result<usize> {
        let mut length = start;
        if start == 15 {
            loop {
                let more = next(at)?;
                length += more;
                ensure!(length <= limit, "too long");
                if more < 255 {
                    break;
                }
            }
        }
        Ok(length)
    };
    while at < block.len() {
        let token = next(&mut at)?;
        let literal = long(token >> 4, &mut at)?;
        let end = at.checked_add(literal).context("too long")?;
        let text = block.get(at..end).context("ends too early")?;
        ensure!(out.len() + literal <= limit, "longer than it says");
        out.extend_from_slice(text);
        at = end;
        // The last part has no copy after it.
        if at == block.len() {
            break;
        }
        let back = next(&mut at)? | next(&mut at)? << 8;
        ensure!(back > 0 && back <= out.len(), "points outside");
        let length = long(token & 15, &mut at)? + 4;
        ensure!(out.len() + length <= limit, "longer than it says");
        // It may copy what it is just writing.
        for _ in 0..length {
            out.push(out[out.len() - back]);
        }
    }
    Ok(out)
}

/// Packs without making it smaller, for tests.
#[cfg(test)]
pub fn pack(text: &[u8]) -> Vec<u8> {
    let mut out = MARK.to_vec();
    out.extend((text.len() as u32).to_le_bytes());
    if text.len() < 15 {
        out.push((text.len() as u8) << 4);
    } else {
        out.push(0xf0);
        let mut rest = text.len() - 15;
        while rest >= 255 {
            out.push(255);
            rest -= 255;
        }
        out.push(rest as u8);
    }
    out.extend(text);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_unpacks_text_and_repeats() {
        for length in [0, 1, 14, 15, 16, 269, 270, 271, 5000] {
            let text = vec![b'x'; length];
            assert_eq!(unpack(&pack(&text)).unwrap(), text, "{length}");
        }
        // "ab", then eight letters from two back.
        let mut file = MARK.to_vec();
        file.extend(11_u32.to_le_bytes());
        file.extend([0x24, b'a', b'b', 2, 0, 0x10, b'!']);
        assert_eq!(unpack(&file).unwrap(), b"ababababab!");
    }

    #[test]
    fn broken_files_end_with_an_error() {
        let good = pack(&[b'y'; 600]);
        for end in 0..good.len() {
            assert!(unpack(&good[..end]).is_err(), "{end}");
        }
        let bad = |block: &[u8]| {
            let mut file = MARK.to_vec();
            file.extend(100_u32.to_le_bytes());
            file.extend(block);
            assert!(unpack(&file).is_err());
        };
        bad(&[0x10, b'a', 0, 0]);
        bad(&[0x10, b'a', 9, 0]);
        bad(&[0x1f, b'a', 1, 0, 255, 255, 0]);
        let mut huge = MARK.to_vec();
        huge.extend(u32::MAX.to_le_bytes());
        assert!(unpack(&huge).is_err());
    }
}
