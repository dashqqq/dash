//! Reads the newer kind of stream pieces, fragmented MP4. As in `ts`, nothing is trusted.

use std::{
    collections::VecDeque,
    fs::File,
    io::{BufReader, Read, Seek},
    path::Path,
};

use crate::frames::{CODE, Fault, Frame, Look, SECOND, Source, rate};

/// Lists of frames. Hours of film stay far below it, because every piece has its own.
const LIST: u64 = 16 << 20;
const FRAME: u32 = 32 << 20;

/// Numbers from a box, in order.
struct Numbers<'a>(&'a [u8]);

impl<'a> Numbers<'a> {
    fn take(&mut self, count: usize) -> Result<&'a [u8], Fault> {
        let (some, rest) = self.0.split_at_checked(count).ok_or(Fault::Broken)?;
        self.0 = rest;
        Ok(some)
    }

    fn number(&mut self, bytes: usize) -> Result<u64, Fault> {
        let bytes = self.take(bytes)?.iter();
        Ok(bytes.fold(0, |value, &byte| value << 8 | u64::from(byte)))
    }

    fn short(&mut self) -> Result<u32, Fault> {
        Ok(self.number(4)? as u32)
    }
}

/// The boxes in a box.
fn boxes(mut bytes: &[u8]) -> impl Iterator<Item = ([u8; 4], &[u8])> {
    std::iter::from_fn(move || {
        let head = bytes.first_chunk::<8>()?;
        let long = u32::from_be_bytes([head[0], head[1], head[2], head[3]]) as usize;
        let body = bytes.get(8..long)?;
        bytes = &bytes[long..];
        Some(([head[4], head[5], head[6], head[7]], body))
    })
}

fn find<'a>(bytes: &'a [u8], path: &[&[u8; 4]]) -> Option<&'a [u8]> {
    path.iter().try_fold(bytes, |bytes, name| {
        boxes(bytes)
            .find(|(found, _)| found == *name)
            .map(|it| it.1)
    })
}

/// What the frames of a track have in common.
#[derive(Clone, Copy, Default)]
struct Usual {
    long: u32,
    size: u32,
    flags: u32,
}

struct Head {
    id: u32,
    scale: u32,
    usual: Usual,
    look: Look,
    /// How long the number before each part of a picture is.
    prefix: usize,
}

/// Where a frame is in the file.
struct Place {
    at: u64,
    size: u32,
    frame: Frame,
}

pub struct Fragments {
    file: BufReader<File>,
    /// The next box.
    at: u64,
    end: u64,
    head: Head,
    /// When the next frame without its own time is decoded.
    clock: u64,
    places: VecDeque<Place>,
}

impl Fragments {
    /// `None` if the file has no such part.
    pub fn open(path: &Path, picture: bool) -> Result<Option<Self>, Fault> {
        let file = File::open(path)?;
        let end = file.metadata()?.len();
        let mut file = BufReader::with_capacity(1 << 16, file);
        let mut at = 0;
        while let Some((name, size, skip)) = next_box(&mut file, at, end)? {
            if name == *b"moov" {
                let moov = read(&mut file, size - skip)?;
                let head = head(&moov, picture)?;
                return Ok(head.map(|head| Self {
                    file,
                    at: at + size,
                    end,
                    head,
                    clock: 0,
                    places: VecDeque::new(),
                }));
            }
            at += size;
        }
        Err(Fault::Unknown)
    }

    /// Reads the next list of frames. False at the end.
    fn step(&mut self) -> Result<bool, Fault> {
        while let Some((name, size, skip)) = next_box(&mut self.file, self.at, self.end)? {
            let start = self.at;
            self.at += size;
            if name == *b"moov" {
                // Some streams say it before every piece. It must stay the same.
                let moov = read(&mut self.file, size - skip)?;
                let again = head(&moov, matches!(self.head.look, Look::Picture { .. }))?;
                if again.is_none_or(|again| again.look != self.head.look) {
                    return Err(Fault::Mixed);
                }
            }
            if name == *b"moof" {
                let moof = read(&mut self.file, size - skip)?;
                self.list(&moof, start)?;
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn list(&mut self, moof: &[u8], start: u64) -> Result<(), Fault> {
        for (name, traf) in boxes(moof) {
            if name == *b"pssh" {
                return Err(Fault::Protected);
            }
            if name != *b"traf" {
                continue;
            }
            let mut head = Numbers(find(traf, &[b"tfhd"]).ok_or(Fault::Broken)?);
            let flags = head.short()?;
            if head.short()? != self.head.id {
                continue;
            }
            if boxes(traf).any(|(name, _)| name == *b"senc" || name == *b"saiz") {
                return Err(Fault::Protected);
            }
            let base = match flags & 1 {
                0 => start,
                _ => head.number(8)?,
            };
            if flags & 2 != 0 {
                head.short()?;
            }
            let mut usual = self.head.usual;
            for (flag, value) in [
                (8, &mut usual.long),
                (0x10, &mut usual.size),
                (0x20, &mut usual.flags),
            ] {
                if flags & flag != 0 {
                    *value = head.short()?;
                }
            }
            if let Some(tfdt) = find(traf, &[b"tfdt"]) {
                let mut tfdt = Numbers(tfdt);
                let version = tfdt.short()? >> 24;
                self.clock = tfdt.number(if version == 1 { 8 } else { 4 })?;
            }
            let mut from = base;
            for (_, trun) in boxes(traf).filter(|(name, _)| name == b"trun") {
                from = self.run(trun, base, from, usual)?;
            }
        }
        Ok(())
    }

    /// Returns where the next frame would be.
    fn run(&mut self, trun: &[u8], base: u64, from: u64, usual: Usual) -> Result<u64, Fault> {
        let mut run = Numbers(trun);
        let flags = run.short()?;
        let count = run.short()?;
        let mut at = from;
        if flags & 1 != 0 {
            let skip = run.short()? as i32;
            at = base.checked_add_signed(skip.into()).ok_or(Fault::Broken)?;
        }
        let first = match flags & 4 {
            0 => None,
            _ => Some(run.short()?),
        };
        if count as usize > trun.len() && flags & 0xf00 != 0 || count > 1 << 20 {
            return Err(Fault::Broken);
        }
        let ticks = |time: i64| {
            let time = i128::from(time) * i128::from(SECOND) / i128::from(self.head.scale);
            i64::try_from(time).map_err(|_| Fault::Broken)
        };
        for number in 0..count {
            let mut own = usual;
            for (flag, value) in [
                (0x100, &mut own.long),
                (0x200, &mut own.size),
                (0x400, &mut own.flags),
            ] {
                if flags & flag != 0 {
                    *value = run.short()?;
                }
            }
            if let Some(first) = first.filter(|_| number == 0) {
                own.flags = first;
            }
            // The number has a sign in the newer version, and old files use one as well.
            let later = match flags & 0x800 {
                0 => 0,
                _ => i64::from(run.short()? as i32),
            };
            if own.size > FRAME {
                return Err(Fault::Broken);
            }
            let decode = i64::try_from(self.clock).map_err(|_| Fault::Broken)?;
            let time = decode.checked_add(later).ok_or(Fault::Broken)?;
            self.places.push_back(Place {
                at,
                size: own.size,
                frame: Frame {
                    time: ticks(time)?,
                    decode: ticks(decode)?,
                    long: ticks(own.long.into())?,
                    is_key: own.flags & 0x1_0000 == 0,
                    bytes: Vec::new(),
                },
            });
            at = at.checked_add(own.size.into()).ok_or(Fault::Broken)?;
            self.clock = self
                .clock
                .checked_add(own.long.into())
                .ok_or(Fault::Broken)?;
        }
        Ok(at)
    }
}

impl Source for Fragments {
    fn look(&self) -> &Look {
        &self.head.look
    }

    fn next(&mut self) -> Result<Option<Frame>, Fault> {
        while self.places.is_empty() {
            if !self.step()? {
                return Ok(None);
            }
        }
        let Some(place) = self.places.pop_front() else {
            return Ok(None);
        };
        if place.at + u64::from(place.size) > self.end {
            return Err(Fault::Broken);
        }
        jump(&mut self.file, place.at)?;
        let bytes = read(&mut self.file, place.size.into())?;
        let mut frame = place.frame;
        frame.bytes = match self.head.look {
            Look::Sound { .. } => bytes,
            // Windows wants a start code where MP4 has the length of a part.
            Look::Picture { .. } => {
                let mut whole = Vec::with_capacity(bytes.len() + 16);
                let mut rest = Numbers(&bytes);
                while !rest.0.is_empty() {
                    let long = rest.number(self.head.prefix)? as usize;
                    whole.extend(CODE);
                    whole.extend(rest.take(long)?);
                }
                whole
            }
        };
        Ok(Some(frame))
    }
}

/// Not `seek`, which would throw away what has been read ahead.
fn jump(file: &mut BufReader<File>, to: u64) -> Result<(), Fault> {
    let now = file.stream_position()?;
    let way = i64::try_from(to).ok().zip(i64::try_from(now).ok());
    let (to, now) = way.ok_or(Fault::Broken)?;
    Ok(file.seek_relative(to - now)?)
}

fn read(file: &mut BufReader<File>, size: u64) -> Result<Vec<u8>, Fault> {
    if size > LIST.max(FRAME.into()) {
        return Err(Fault::Broken);
    }
    let mut bytes = vec![0; size as usize];
    file.read_exact(&mut bytes)?;
    Ok(bytes)
}

/// Its name, its whole size, and how much of that is its head. Leaves the file at its body.
fn next_box(
    file: &mut BufReader<File>,
    at: u64,
    end: u64,
) -> Result<Option<([u8; 4], u64, u64)>, Fault> {
    if at + 8 > end {
        return Ok(None);
    }
    jump(file, at)?;
    let mut head = [0; 8];
    file.read_exact(&mut head)?;
    let mut size = u64::from(u32::from_be_bytes([head[0], head[1], head[2], head[3]]));
    let mut skip = 8;
    if size == 1 {
        let mut long = [0; 8];
        file.read_exact(&mut long)?;
        size = u64::from_be_bytes(long);
        skip = 16;
    } else if size == 0 {
        size = end - at;
    }
    if size < skip || size > end - at {
        return Err(Fault::Broken);
    }
    Ok(Some(([head[4], head[5], head[6], head[7]], size, skip)))
}

fn head(moov: &[u8], picture: bool) -> Result<Option<Head>, Fault> {
    if boxes(moov).any(|(name, _)| name == *b"pssh") {
        return Err(Fault::Protected);
    }
    for (_, trak) in boxes(moov).filter(|(name, _)| name == b"trak") {
        let kind = find(trak, &[b"mdia", b"hdlr"]).and_then(|it| it.get(8..12));
        let wanted: &[u8] = if picture { b"vide" } else { b"soun" };
        if kind != Some(wanted) {
            continue;
        }
        let part = |path: &[&[u8; 4]]| find(trak, path).ok_or(Fault::Broken);
        let mut tkhd = Numbers(part(&[b"tkhd"])?);
        let version = tkhd.short()? >> 24;
        tkhd.take(if version == 1 { 16 } else { 8 })?;
        let id = tkhd.short()?;
        let mut mdhd = Numbers(part(&[b"mdia", b"mdhd"])?);
        let version = mdhd.short()? >> 24;
        mdhd.take(if version == 1 { 16 } else { 8 })?;
        let scale = mdhd.short()?;
        if scale == 0 {
            return Err(Fault::Broken);
        }
        let stsd = part(&[b"mdia", b"minf", b"stbl", b"stsd"])?;
        let entries = stsd.get(8..).ok_or(Fault::Broken)?;
        let (name, entry) = boxes(entries).next().ok_or(Fault::Broken)?;
        let (look, prefix) = match &name {
            b"avc1" | b"avc3" => seen(entry)?,
            b"mp4a" => (heard(entry)?, 0),
            b"encv" | b"enca" => return Err(Fault::Protected),
            _ => return Err(Fault::Unknown),
        };
        let mut usual = Usual::default();
        let mvex = find(moov, &[b"mvex"]).ok_or(Fault::Unknown)?;
        for (_, trex) in boxes(mvex).filter(|(name, _)| name == b"trex") {
            let mut trex = Numbers(trex);
            trex.short()?;
            if trex.short()? == id {
                trex.short()?;
                usual.long = trex.short()?;
                usual.size = trex.short()?;
                usual.flags = trex.short()?;
            }
        }
        return Ok(Some(Head {
            id,
            scale,
            usual,
            look,
            prefix,
        }));
    }
    Ok(None)
}

fn seen(entry: &[u8]) -> Result<(Look, usize), Fault> {
    let mut size = Numbers(entry.get(24..28).ok_or(Fault::Broken)?);
    let (width, height) = (size.number(2)? as u32, size.number(2)? as u32);
    let avcc = find(entry.get(78..).ok_or(Fault::Broken)?, &[b"avcC"]);
    let mut avcc = Numbers(avcc.ok_or(Fault::Broken)?);
    let prefix = usize::from(avcc.take(5)?[4] & 3) + 1;
    let mut header = Vec::new();
    for mask in [0x1f, 0xff] {
        for _ in 0..avcc.number(1)? & mask {
            let long = avcc.number(2)? as usize;
            header.extend(CODE);
            header.extend(avcc.take(long)?);
        }
    }
    // The sets may also come with the frames, but the file needs them at its beginning.
    if header.is_empty() || width == 0 || height == 0 {
        return Err(Fault::Unknown);
    }
    Ok((
        Look::Picture {
            width,
            height,
            header,
        },
        prefix,
    ))
}

fn heard(entry: &[u8]) -> Result<Look, Fault> {
    let esds = find(entry.get(28..).ok_or(Fault::Unknown)?, &[b"esds"]);
    let mut esds = Numbers(esds.ok_or(Fault::Unknown)?);
    esds.short()?;
    // One description in another. Each begins with its kind and its length.
    let config = loop {
        let kind = esds.number(1)?;
        let mut long = 0;
        for _ in 0..4 {
            let part = esds.number(1)? as usize;
            long = long << 7 | part & 0x7f;
            if part & 0x80 == 0 {
                break;
            }
        }
        match kind {
            3 => {
                esds.number(2)?;
                let flags = esds.number(1)?;
                if flags & 0xe0 != 0 {
                    return Err(Fault::Unknown);
                }
            }
            // Only AAC.
            4 => match esds.number(1)? {
                0x40 | 0x67 => {
                    esds.take(12)?;
                }
                _ => return Err(Fault::Unknown),
            },
            5 => break esds.take(long)?.to_vec(),
            _ => return Err(Fault::Unknown),
        }
    };
    let bits = config.first_chunk::<2>().ok_or(Fault::Broken)?;
    let bits = u16::from_be_bytes(*bits);
    let index = (bits >> 7 & 0xf) as u8;
    let mut stated = Numbers(entry.get(16..28).ok_or(Fault::Broken)?);
    let mut channels = stated.number(2)? as u32;
    stated.take(6)?;
    let mut hertz = stated.short()? >> 16;
    // The description is right if both say something.
    if let Some(rate) = rate(index) {
        hertz = rate;
        let count = u32::from(bits >> 3 & 0xf);
        if count > 0 {
            channels = count;
        }
    }
    if hertz == 0 || channels == 0 || channels > 8 {
        return Err(Fault::Unknown);
    }
    Ok(Look::Sound {
        rate: hertz,
        channels,
        config,
    })
}
