//! Puts picture and sound together in one MP4 file, with the media tools of Windows. Nothing
//! is encoded again, so nothing gets worse.

use std::{
    ffi::c_void,
    fs::File,
    io::Read,
    path::{Path, PathBuf},
};

use windows::{
    Win32::{
        Media::MediaFoundation::*,
        System::{
            Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize},
            LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW},
        },
    },
    core::{Error, HRESULT, HSTRING, Interface, PCSTR, PCWSTR, Result, s, w},
};

use crate::{
    frames::{Fault, Frame, Look, Source},
    mp4::Fragments,
    ts::{Bare, Stream},
};

/// A stretch of the film whose time runs without a jump.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Section {
    pub picture: PathBuf,
    /// If it does not come with the picture.
    pub sound: Option<PathBuf>,
}

impl From<Error> for Fault {
    fn from(error: Error) -> Self {
        const FULL: HRESULT = HRESULT(0x8007_0070_u32 as i32);
        match error.code() == FULL {
            true => Self::DiskFull,
            false => Self::Unknown,
        }
    }
}

/// What `GetProcAddress` returns.
type Found = unsafe extern "system" fn() -> isize;
type Start = unsafe extern "system" fn(u32, u32) -> HRESULT;
type Stop = unsafe extern "system" fn() -> HRESULT;
type NewSample = unsafe extern "system" fn(*mut Option<IMFSample>) -> HRESULT;
type NewBuffer = unsafe extern "system" fn(u32, *mut Option<IMFMediaBuffer>) -> HRESULT;
type NewKind = unsafe extern "system" fn(*mut Option<IMFMediaType>) -> HRESULT;
type NewAttributes = unsafe extern "system" fn(*mut Option<IMFAttributes>, u32) -> HRESULT;
type Writer = unsafe extern "system" fn(
    PCWSTR,
    *mut c_void,
    *mut c_void,
    *mut Option<IMFSinkWriter>,
) -> HRESULT;

/// The functions are looked up only here. If dash named them the usual way, Windows would
/// load its media tools with every start of dash, and an edition of Windows without them
/// could not start dash at all.
struct Tools {
    stop: Stop,
    attributes: NewAttributes,
    sample: NewSample,
    buffer: NewBuffer,
    kind: NewKind,
    writer: Writer,
}

impl Tools {
    fn start() -> Result<Self> {
        // SAFETY: Both files come from the folder of Windows. The names and types are those
        // of the documentation. COM is ended in `drop` on the same thread.
        unsafe {
            let load = |name: PCWSTR| LoadLibraryExW(name, None, LOAD_LIBRARY_SEARCH_SYSTEM32);
            let (base, files) = (load(w!("mfplat.dll"))?, load(w!("mfreadwrite.dll"))?);
            let find =
                |library, name: PCSTR| GetProcAddress(library, name).ok_or_else(Error::from_thread);
            let start = std::mem::transmute::<Found, Start>(find(base, s!("MFStartup"))?);
            let tools = Self {
                stop: std::mem::transmute::<Found, Stop>(find(base, s!("MFShutdown"))?),
                attributes: std::mem::transmute::<Found, NewAttributes>(find(
                    base,
                    s!("MFCreateAttributes"),
                )?),
                sample: std::mem::transmute::<Found, NewSample>(find(base, s!("MFCreateSample"))?),
                buffer: std::mem::transmute::<Found, NewBuffer>(find(
                    base,
                    s!("MFCreateMemoryBuffer"),
                )?),
                kind: std::mem::transmute::<Found, NewKind>(find(base, s!("MFCreateMediaType"))?),
                writer: std::mem::transmute::<Found, Writer>(find(
                    files,
                    s!("MFCreateSinkWriterFromURL"),
                )?),
            };
            CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
            if let Err(error) = start(MF_VERSION, MFSTARTUP_NOSOCKET).ok() {
                CoUninitialize();
                return Err(error);
            }
            Ok(tools)
        }
    }

    fn attributes(&self) -> Result<IMFAttributes> {
        let mut attributes = None;
        // SAFETY: A valid out pointer.
        unsafe {
            (self.attributes)(&mut attributes, 2).ok()?;
            let attributes = attributes.ok_or_else(Error::empty)?;
            // Only what is there. Nothing is decoded or encoded.
            attributes.SetUINT32(&MF_READWRITE_DISABLE_CONVERTERS, 1)?;
            Ok(attributes)
        }
    }

    /// What a picture or a sound is, in the words of Windows.
    fn kind(&self, look: &Look) -> Result<IMFMediaType> {
        let mut kind = None;
        // SAFETY: A valid out pointer, and a live object on this thread.
        unsafe {
            (self.kind)(&mut kind).ok()?;
            let kind = kind.ok_or_else(Error::empty)?;
            match look {
                Look::Picture {
                    width,
                    height,
                    header,
                } => {
                    kind.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
                    kind.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_H264)?;
                    let size = u64::from(*width) << 32 | u64::from(*height);
                    kind.SetUINT64(&MF_MT_FRAME_SIZE, size)?;
                    kind.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, 1 << 32 | 1)?;
                    kind.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
                    // Every frame carries its own time, so these two only have to be there.
                    kind.SetUINT64(&MF_MT_FRAME_RATE, 30 << 32 | 1)?;
                    kind.SetUINT32(&MF_MT_AVG_BITRATE, 1_000_000)?;
                    kind.SetBlob(&MF_MT_MPEG_SEQUENCE_HEADER, header)?;
                }
                Look::Sound {
                    rate,
                    channels,
                    config,
                } => {
                    kind.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
                    kind.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_AAC)?;
                    kind.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, *rate)?;
                    kind.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, *channels)?;
                    kind.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
                    kind.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, 16_000)?;
                    // The end of `HEAACWAVEINFO`: bare frames, and no level.
                    let user = [&[0, 0, 0xfe, 0, 0, 0, 0, 0, 0, 0, 0, 0][..], config].concat();
                    kind.SetBlob(&MF_MT_USER_DATA, &user)?;
                }
            }
            Ok(kind)
        }
    }

    fn sample(&self, frame: &Frame, shift: i64) -> Result<IMFSample> {
        let (mut sample, mut buffer) = (None, None);
        let size = frame.bytes.len() as u32;
        // SAFETY: Valid out pointers and live objects on this thread. The buffer has the size
        // that was asked for.
        unsafe {
            (self.buffer)(size, &mut buffer).ok()?;
            (self.sample)(&mut sample).ok()?;
            let buffer = buffer.ok_or_else(Error::empty)?;
            let sample = sample.ok_or_else(Error::empty)?;
            let mut to = std::ptr::null_mut();
            buffer.Lock(&mut to, None, None)?;
            to.copy_from_nonoverlapping(frame.bytes.as_ptr(), frame.bytes.len());
            buffer.Unlock()?;
            buffer.SetCurrentLength(size)?;
            sample.AddBuffer(&buffer)?;
            sample.SetSampleTime(frame.time + shift)?;
            sample.SetSampleDuration(frame.long)?;
            let decode = (frame.decode + shift) as u64;
            sample.SetUINT64(&MFSampleExtension_DecodeTimestamp, decode)?;
            sample.SetUINT32(&MFSampleExtension_CleanPoint, frame.is_key.into())?;
            Ok(sample)
        }
    }

    fn write(&self, path: &Path) -> Result<IMFSinkWriter> {
        let attributes = self.attributes()?;
        let mut writer = None;
        // SAFETY: As above.
        unsafe {
            attributes.SetUINT32(&MF_SINK_WRITER_DISABLE_THROTTLING, 1)?;
            attributes.SetGUID(&MF_TRANSCODE_CONTAINERTYPE, &MFTranscodeContainerType_MPEG4)?;
            (self.writer)(
                PCWSTR(HSTRING::from(path).as_ptr()),
                std::ptr::null_mut(),
                attributes.as_raw(),
                &mut writer,
            )
            .ok()?;
        }
        writer.ok_or_else(Error::empty)
    }
}

impl Drop for Tools {
    fn drop(&mut self) {
        // SAFETY: Belongs to the successful start on this thread. Everything made with it is
        // gone by now.
        unsafe {
            let _ = (self.stop)();
            CoUninitialize();
        }
    }
}

/// What `save` has put into this folder.
pub fn sections(folder: &Path) -> Vec<Section> {
    let there = |name: String| Some(folder.join(name)).filter(|it| it.is_file());
    let one = |number| {
        Some(Section {
            picture: there(format!("{number}.picture"))?,
            sound: there(format!("{number}.sound")),
        })
    };
    (0..).map_while(one).collect()
}

/// Looks at the beginning of a track.
pub fn taste(path: &Path, picture: bool) -> std::result::Result<(), Fault> {
    one(path, picture)?.map(|_| ()).ok_or(Fault::Unknown)
}

struct Input {
    source: Box<dyn Source>,
    next: Option<Frame>,
}

/// Writes one MP4 file.
pub fn join(sections: &[Section], out: &Path) -> std::result::Result<(), Fault> {
    if sections.is_empty() {
        return Err(Fault::Broken);
    }
    let tools = Tools::start().map_err(|_| Fault::NoTools)?;
    let writer = tools.write(out)?;
    let mut looks = Vec::<Look>::new();
    // Where the section begins in the new file.
    let mut begin = 0;
    for section in sections {
        let mut inputs = Vec::new();
        for mut source in open(section)? {
            // A track without anything in it is a mistake, and nobody would see it.
            let next = Some(source.next()?.ok_or(Fault::Broken)?);
            inputs.push(Input { source, next });
        }
        let these: Vec<_> = inputs.iter().map(|it| it.source.look().clone()).collect();
        if looks.is_empty() {
            for look in &these {
                let kind = tools.kind(look)?;
                // SAFETY: Live objects on this thread. The streams are numbered from 0 in the
                // order in which they are added.
                unsafe {
                    let stream = writer.AddStream(&kind)?;
                    writer.SetInputMediaType(stream, &kind, None)?;
                }
            }
            // SAFETY: A live object on this thread.
            unsafe { writer.BeginWriting() }?;
            looks = these;
        } else if looks != these {
            return Err(Fault::Mixed);
        }
        let first = |input: &Input| input.next.as_ref().map(|it| it.decode.min(it.time));
        let shift = begin - inputs.iter().filter_map(first).min().unwrap_or(0);
        // Always the one that is furthest behind, as a player needs them.
        loop {
            let next = |at: usize| Some((inputs[at].next.as_ref()?.decode, at));
            let Some((_, at)) = (0..inputs.len()).filter_map(next).min() else {
                break;
            };
            let after = inputs[at].source.next()?;
            let Some(frame) = std::mem::replace(&mut inputs[at].next, after) else {
                break;
            };
            let sample = tools.sample(&frame, shift)?;
            // SAFETY: Live objects on this thread.
            unsafe { writer.WriteSample(at as u32, &sample) }?;
            begin = begin.max(frame.time + shift + frame.long);
        }
    }
    // SAFETY: A live object on this thread.
    unsafe { writer.Finalize() }?;
    Ok(())
}

/// The picture and then the sound, if there is one.
fn open(section: &Section) -> std::result::Result<Vec<Box<dyn Source>>, Fault> {
    let picture = one(&section.picture, true)?.ok_or(Fault::Unknown)?;
    let sound = match &section.sound {
        Some(path) => Some(one(path, false)?.ok_or(Fault::Unknown)?),
        None => one(&section.picture, false)?,
    };
    Ok([Some(picture), sound].into_iter().flatten().collect())
}

fn one(path: &Path, picture: bool) -> std::result::Result<Option<Box<dyn Source>>, Fault> {
    let mut head = [0; 12];
    File::open(path)?.read_exact(&mut head)?;
    fn boxed(source: impl Source + 'static) -> Box<dyn Source> {
        Box::new(source)
    }
    Ok(match (&head[..3], &head[4..8]) {
        ([0x47, ..], _) => Stream::open(path, picture)?.map(boxed),
        (_, b"ftyp" | b"styp" | b"moov") => Fragments::open(path, picture)?.map(boxed),
        (b"ID3", _) | ([0xff, ..], _) if !picture => Some(boxed(Bare::open(path)?)),
        _ => return Err(Fault::Unknown),
    })
}
