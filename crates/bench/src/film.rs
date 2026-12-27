//! Makes small films for tests: with one flash and one beep at the start of every second, as
//! one file, in pieces of MP4, and in pieces of the older MPEG kind.

use std::path::Path;

use anyhow::{Context, Result, ensure};
use windows::{
    Win32::{
        Media::MediaFoundation::*,
        System::Com::{COINIT_MULTITHREADED, CoInitializeEx},
    },
    core::HSTRING,
};

pub const FRAMES: i64 = 30;
const TICKS: i64 = 10_000_000;
const RATE: i64 = 48_000;

/// What a film contains.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum What {
    Picture,
    Sound,
    Both,
}

fn begin() -> Result<()> {
    // SAFETY: Balanced at the end of the process, which only tests.
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
        MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET)?;
    }
    Ok(())
}

/// `pieces` makes a file that can be cut, as streams use it.
pub fn make(path: &Path, what: What, pieces: bool, seconds: i64, height: u32) -> Result<()> {
    begin()?;
    let width = height * 16 / 9 / 2 * 2;
    // SAFETY: Live objects on this thread, valid out pointers, and buffers that are as long
    // as they say.
    unsafe {
        let mut attributes = None;
        MFCreateAttributes(&mut attributes, 1)?;
        let attributes = attributes.context("no attributes")?;
        let container = match pieces {
            true => &MFTranscodeContainerType_FMPEG4,
            false => &MFTranscodeContainerType_MPEG4,
        };
        attributes.SetGUID(&MF_TRANSCODE_CONTAINERTYPE, container)?;
        let writer = MFCreateSinkWriterFromURL(&HSTRING::from(path), None, &attributes)?;
        let kind = |major: &windows::core::GUID, sub: &windows::core::GUID| {
            let kind = MFCreateMediaType()?;
            kind.SetGUID(&MF_MT_MAJOR_TYPE, major)?;
            kind.SetGUID(&MF_MT_SUBTYPE, sub)?;
            windows::core::Result::Ok(kind)
        };
        let picture = |sub| {
            let kind = kind(&MFMediaType_Video, sub)?;
            kind.SetUINT32(&MF_MT_INTERLACE_MODE, 2)?;
            kind.SetUINT64(
                &MF_MT_FRAME_SIZE,
                u64::from(width) << 32 | u64::from(height),
            )?;
            kind.SetUINT64(&MF_MT_FRAME_RATE, (FRAMES as u64) << 32 | 1)?;
            windows::core::Result::Ok(kind)
        };
        let sound = |sub| {
            let kind = kind(&MFMediaType_Audio, sub)?;
            kind.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
            kind.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, RATE as u32)?;
            kind.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, 2)?;
            windows::core::Result::Ok(kind)
        };
        let (mut seen, mut heard) = (None, None);
        if what != What::Sound {
            let kind = picture(&MFVideoFormat_H264)?;
            kind.SetUINT32(&MF_MT_AVG_BITRATE, height * 2000)?;
            kind.SetUINT32(&MF_MT_MPEG2_PROFILE, 77)?;
            kind.SetUINT32(&MF_MT_MAX_KEYFRAME_SPACING, 2 * FRAMES as u32)?;
            let stream = writer.AddStream(&kind)?;
            writer.SetInputMediaType(stream, &picture(&MFVideoFormat_NV12)?, None)?;
            seen = Some(stream);
        }
        if what != What::Picture {
            let kind = sound(&MFAudioFormat_AAC)?;
            kind.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, 12_000)?;
            let stream = writer.AddStream(&kind)?;
            writer.SetInputMediaType(stream, &sound(&MFAudioFormat_PCM)?, None)?;
            heard = Some(stream);
        }
        writer.BeginWriting()?;
        let put = |stream: u32, bytes: &[u8], frame: i64| {
            let buffer = MFCreateMemoryBuffer(bytes.len() as u32)?;
            let mut to = std::ptr::null_mut();
            buffer.Lock(&mut to, None, None)?;
            to.copy_from_nonoverlapping(bytes.as_ptr(), bytes.len());
            buffer.Unlock()?;
            buffer.SetCurrentLength(bytes.len() as u32)?;
            let sample = MFCreateSample()?;
            sample.AddBuffer(&buffer)?;
            sample.SetSampleTime(frame * TICKS / FRAMES)?;
            sample.SetSampleDuration(TICKS / FRAMES)?;
            writer.WriteSample(stream, &sample)
        };
        let mut dots = vec![128u8; (width * height * 3 / 2) as usize];
        for frame in 0..seconds * FRAMES {
            if let Some(stream) = seen {
                for (at, dot) in dots[..(width * height) as usize].iter_mut().enumerate() {
                    let (x, y) = (at as i64 % i64::from(width), at as i64 / i64::from(width));
                    *dot = match frame % FRAMES < 3 {
                        true => 235,
                        false => ((x + y + frame * 4) % 160 + 30) as u8,
                    };
                }
                put(stream, &dots, frame)?;
            }
            if let Some(stream) = heard {
                let each = RATE / FRAMES;
                let value = |at: i64| match at % RATE < RATE / 10 {
                    true => ((at as f64 * 0.13).sin() * 12_000.) as i16,
                    false => 0,
                };
                let wave = (0..each).map(|at| value(frame * each + at));
                let bytes: Vec<u8> = wave
                    .flat_map(|it| [it.to_le_bytes(), it.to_le_bytes()].concat())
                    .collect();
                put(stream, &bytes, frame)?;
            }
        }
        writer.Finalize()?;
    }
    Ok(())
}

/// Cuts a film with one track into what comes first, and pieces of at least this many seconds.
/// Windows writes where in the whole file everything is, which is wrong in a piece.
pub fn cut(film: &[u8], seconds: u64) -> Result<(Vec<u8>, Vec<Vec<u8>>)> {
    let (mut first, mut pieces) = (Vec::new(), Vec::<Vec<u8>>::new());
    let word =
        |bytes: &[u8], at: usize| anyhow::Ok(u32::from_be_bytes(bytes[at..at + 4].try_into()?));
    let found = |bytes: &[u8], name: &[u8]| bytes.windows(4).position(|it| it == name);
    let scale = found(film, b"mdhd").context("no clock")?;
    let scale = u64::from(word(film, scale + 16)?);
    let (mut at, mut clock, mut next) = (0, 0u64, 0);
    while at + 8 <= film.len() {
        let size = word(film, at)? as usize;
        ensure!(size >= 8 && at + size <= film.len(), "a strange film");
        let whole = &film[at..at + size];
        at += size;
        match &whole[4..8] {
            b"ftyp" | b"moov" => first.extend(whole),
            b"moof" => {
                if clock >= next * scale {
                    pieces.push(Vec::new());
                    next = clock / scale + seconds;
                }
                let trun = found(whole, b"trun").context("no list")? - 4;
                let mut trun = whole[trun..trun + word(whole, trun)? as usize].to_vec();
                let mut traf = [
                    &28u32.to_be_bytes()[..],
                    b"trafXXXXtfhd",
                    &[0, 2, 0, 0, 0, 0, 0, 1],
                ]
                .concat();
                traf[8..12].copy_from_slice(&16u32.to_be_bytes());
                // Which track it is.
                let tfhd = found(whole, b"tfhd").context("no head")?;
                traf[20..24].copy_from_slice(&whole[tfhd + 8..tfhd + 12]);
                traf.extend(
                    [
                        &20u32.to_be_bytes()[..],
                        b"tfdt",
                        &[1, 0, 0, 0],
                        &clock.to_be_bytes(),
                    ]
                    .concat(),
                );
                let whole_size = 8 + 16 + traf.len() + trun.len();
                trun[16..20].copy_from_slice(&(whole_size as u32 + 8).to_be_bytes());
                for frame in 0..word(&trun, 12)? as usize {
                    clock += u64::from(word(&trun, 20 + frame * 16)?);
                }
                traf.extend(trun);
                let long = traf.len() as u32;
                traf[..4].copy_from_slice(&long.to_be_bytes());
                let piece = pieces.last_mut().context("no beginning")?;
                piece.extend((whole_size as u32).to_be_bytes());
                piece.extend(b"moof");
                piece.extend(&whole[8..24]);
                piece.extend(traf);
            }
            b"mdat" => pieces.last_mut().context("no beginning")?.extend(whole),
            // Lists of places, which would be wrong now.
            _ => {}
        }
    }
    Ok((first, pieces))
}

/// One frame of picture, or one of sound.
pub struct Bit {
    pub is_picture: bool,
    pub time: i64,
    pub decode: i64,
    pub is_key: bool,
    pub bytes: Vec<u8>,
}

/// Everything in a film, still packed, in the order of the file.
pub fn bits(path: &Path) -> Result<Vec<Bit>> {
    begin()?;
    let mut bits = Vec::new();
    // SAFETY: As above.
    unsafe {
        let reader = MFCreateSourceReaderFromURL(&HSTRING::from(path), None)?;
        for (stream, is_picture) in [
            (MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32, true),
            (MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32, false),
        ] {
            if reader.SetStreamSelection(stream, true).is_err() {
                continue;
            }
            loop {
                let (mut flags, mut time, mut sample) = (0, 0, None);
                let (flags_to, time_to) = (Some(&raw mut flags), Some(&raw mut time));
                reader.ReadSample(stream, 0, None, flags_to, time_to, Some(&mut sample))?;
                if let Some(sample) = sample {
                    let buffer = sample.ConvertToContiguousBuffer()?;
                    let (mut from, mut size) = (std::ptr::null_mut(), 0);
                    buffer.Lock(&mut from, None, Some(&mut size))?;
                    let bytes = std::slice::from_raw_parts(from, size as usize).to_vec();
                    buffer.Unlock()?;
                    let decode = sample.GetUINT64(&MFSampleExtension_DecodeTimestamp);
                    bits.push(Bit {
                        is_picture,
                        time,
                        decode: decode.map_or(time, |it| it as i64),
                        is_key: sample.GetUINT32(&MFSampleExtension_CleanPoint) == Ok(1),
                        bytes,
                    });
                }
                if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                    break;
                }
            }
        }
    }
    Ok(bits)
}

/// The same film as pieces of an MPEG transport stream, each beginning with a whole picture.
pub fn stream(bits: &[Bit], seconds: i64) -> Vec<Vec<u8>> {
    let mut order: Vec<&Bit> = bits.iter().collect();
    order.sort_by_key(|bit| (bit.decode, !bit.is_picture));
    let mut pieces = Vec::new();
    let mut packets = Packets::default();
    let mut end = seconds * TICKS;
    for bit in order {
        if bit.is_picture && bit.is_key && bit.time >= end {
            pieces.push(std::mem::take(&mut packets.bytes));
            end += seconds * TICKS;
        }
        if packets.bytes.is_empty() {
            packets.tables();
        }
        packets.put(bit);
    }
    pieces.push(packets.bytes);
    pieces
}

#[derive(Default)]
struct Packets {
    bytes: Vec<u8>,
    counts: [u8; 4],
    /// Some makers give picture and sound other numbers in every piece.
    swapped: bool,
}

const PLACES: [u16; 4] = [0, 0x100, 0x101, 0x102];

impl Packets {
    fn packet(&mut self, place: usize, begins: bool, clock: Option<i64>, from: &mut &[u8]) {
        let start = self.bytes.len();
        let id = PLACES[match (self.swapped, place) {
            (true, 2) => 3,
            (true, 3) => 2,
            _ => place,
        }];
        let count = self.counts[place];
        self.counts[place] = (count + 1) % 16;
        let mut extra = Vec::new();
        if let Some(clock) = clock {
            extra.push(0x10);
            extra.extend([
                (clock >> 25) as u8,
                (clock >> 17) as u8,
                (clock >> 9) as u8,
                (clock >> 1) as u8,
                (clock << 7) as u8 | 0x7e,
                0,
            ]);
        }
        let room = 184 - if extra.is_empty() { 0 } else { extra.len() + 1 };
        let take = room.min(from.len());
        let fill = room - take;
        self.bytes.extend([
            0x47,
            (id >> 8) as u8 | if begins { 0x40 } else { 0 },
            id as u8,
            count
                | if fill > 0 || !extra.is_empty() {
                    0x30
                } else {
                    0x10
                },
        ]);
        if fill > 0 || !extra.is_empty() {
            let long = 183 - take;
            self.bytes.push(long as u8);
            if long > 0 {
                if extra.is_empty() {
                    extra.push(0);
                }
                extra.resize(long, 0xff);
                self.bytes.extend(extra);
            }
        }
        self.bytes.extend(&from[..take]);
        *from = &from[take..];
        debug_assert_eq!(self.bytes.len() - start, 188);
    }

    /// Says what is where.
    fn tables(&mut self) {
        self.swapped = !self.swapped;
        let (picture, sound) = if self.swapped { (2, 1) } else { (1, 2) };
        let programs = [0, 0xb0, 13, 0, 1, 0xc1, 0, 0, 0, 1, 0xe1, 0];
        let streams = [
            2, 0xb0, 23, 0, 1, 0xc1, 0, 0, 0xe1, 1, 0xf0, 0, 0x1b, 0xe1, picture, 0xf0, 0, 0x0f,
            0xe1, sound, 0xf0, 0,
        ];
        for (place, table) in [(0, &programs[..]), (1, &streams[..])] {
            let mut bytes = vec![0];
            bytes.extend(table);
            bytes.extend(check(table).to_be_bytes());
            bytes.resize(184, 0xff);
            self.packet(place, true, None, &mut &bytes[..]);
        }
    }

    fn put(&mut self, bit: &Bit) {
        // One and a half seconds after zero, as is usual. In steps of 1/90000 second.
        let ticks = |time: i64| time * 9 / 1000 + 126_000;
        let mark = |head: u8, time: i64| {
            [
                head << 4 | ((time >> 29) as u8 & 0xe) | 1,
                (time >> 22) as u8,
                (time >> 14) as u8 | 1,
                (time >> 7) as u8,
                (time << 1) as u8 | 1,
            ]
        };
        let mut bytes = vec![0, 0, 1];
        if bit.is_picture {
            bytes.extend([0xe0, 0, 0, 0x80, 0xc0, 10]);
            bytes.extend(mark(3, ticks(bit.time)));
            bytes.extend(mark(1, ticks(bit.decode)));
            // Where one frame ends.
            if !bit.bytes.starts_with(&[0, 0, 0, 1, 9]) {
                bytes.extend([0, 0, 0, 1, 9, 0xf0]);
            }
        } else {
            let long = bit.bytes.len() + 7;
            let whole = long + 8;
            bytes.extend([0xc0, (whole >> 8) as u8, whole as u8, 0x80, 0x80, 5]);
            bytes.extend(mark(2, ticks(bit.time)));
            // 48 kHz, two channels.
            bytes.extend([0xff, 0xf1, 0x4c, 0x80 | (long >> 11) as u8]);
            bytes.extend([(long >> 3) as u8, (long << 5) as u8 | 0x1f, 0xfc]);
        }
        bytes.extend(&bit.bytes);
        let place = if bit.is_picture { 2 } else { 3 };
        let mut from = &bytes[..];
        let clock = bit.is_picture.then(|| ticks(bit.decode) - 9000);
        self.packet(place, true, clock, &mut from);
        while !from.is_empty() {
            self.packet(place, false, None, &mut from);
        }
    }
}

fn check(bytes: &[u8]) -> u32 {
    bytes.iter().fold(u32::MAX, |sum, &byte| {
        (0..8).fold(sum ^ u32::from(byte) << 24, |sum, _| {
            sum << 1 ^ if sum >> 31 == 1 { 0x04c1_1db7 } else { 0 }
        })
    })
}
