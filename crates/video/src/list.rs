//! Reads the lists that say which pieces a film has: HLS playlists and DASH manifests.
//!
//! They come from websites. Whatever is encrypted, still running, or not understood is
//! refused as a whole; dash never saves half a film and calls it a film.

use speed::Version;
use url::Url;

use crate::{Trouble, frames::SECOND};

/// A film of ten hours in pieces of two seconds has fewer.
const PIECES: usize = 40_000;
const QUALITIES: usize = 200;
/// Longer than any real one.
const ADDRESS: usize = 8000;
/// No piece ends later in its file.
const END: u64 = 1 << 40;
/// What all pieces of all qualities may need in memory. A list of one page can name millions.
const ROOM: usize = 100 << 20;

#[derive(Clone, Debug, PartialEq)]
pub struct Piece {
    pub url: String,
    /// The first byte and the one after the last.
    pub range: Option<(u64, u64)>,
    /// If the file must be a certain version, because it is fetched in many parts.
    pub same: Option<Version>,
    pub seconds: f64,
}

impl Piece {
    fn new(url: Url, range: Option<(u64, u64)>, seconds: f64) -> Self {
        Self {
            url: url.into(),
            range,
            same: None,
            seconds,
        }
    }
}

/// Pieces that make one file when they are put one after the other.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Track {
    pub pieces: Vec<Piece>,
    /// It is one large file, whose size must be asked for.
    pub is_whole: bool,
}

/// A stretch without a jump in time.
#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    pub picture: Track,
    pub sound: Option<Track>,
}

/// Where a quality is described.
#[derive(Clone, Debug, PartialEq)]
pub enum Place {
    /// In lists of their own.
    Lists {
        picture: Url,
        sound: Option<Url>,
    },
    Here(Vec<Part>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Quality {
    pub width: u32,
    pub height: u32,
    /// Bits for each second.
    pub bits: u64,
    /// `bits` is what it needs on average, and not at most.
    pub is_average: bool,
    pub place: Place,
}

#[derive(Clone, Debug, PartialEq)]
pub enum List {
    /// The best first.
    Qualities(Vec<Quality>),
    /// One quality, about which the list says nothing.
    Pieces(Vec<Track>),
}

/// Only what Windows can put into a file, and what dash has been tried with.
fn is_known(codecs: &str) -> bool {
    let known = |codec: &str| {
        ["avc1", "avc3", "mp4a.40"]
            .iter()
            .any(|it| codec.starts_with(it))
    };
    codecs.split(',').map(str::trim).all(known)
}

fn join(base: &Url, to: &str) -> Result<Url, Trouble> {
    let url = base.join(to.trim()).map_err(|_| Trouble::Broken)?;
    // Never from an encrypted page to one that is not, and never to files of this PC.
    let fits = match url.scheme() {
        "https" => true,
        "http" => base.scheme() == "http",
        _ => false,
    };
    if url.as_str().len() > ADDRESS {
        return Err(Trouble::Broken);
    }
    let named = !url.username().is_empty() || url.password().is_some();
    match fits && !named {
        true => Ok(url),
        false => Err(Trouble::Unknown),
    }
}

/// `base` is where the list came from in the end.
pub fn read(text: &str, base: &str) -> Result<List, Trouble> {
    let base = Url::parse(base).map_err(|_| Trouble::Broken)?;
    let text = text.trim_start_matches('\u{feff}').trim_start();
    if text.starts_with("#EXTM3U") {
        hls(text, &base)
    } else if text.starts_with('<') {
        dash(text, &base).map(List::Qualities)
    } else {
        Err(Trouble::Unknown)
    }
}

// HLS

/// `NAME=value` and `NAME="value, with commas"`.
fn attributes(mut text: &str) -> Vec<(&str, &str)> {
    let mut all = Vec::new();
    while let Some((name, rest)) = text.split_once('=') {
        let (value, rest) = match rest.strip_prefix('"') {
            Some(rest) => {
                let (value, rest) = rest.split_once('"').unwrap_or((rest, ""));
                (value, rest.strip_prefix(',').unwrap_or(rest))
            }
            None => rest.split_once(',').unwrap_or((rest, "")),
        };
        all.push((name.trim(), value.trim()));
        text = rest;
    }
    all
}

fn get<'a>(all: &[(&str, &'a str)], name: &str) -> Option<&'a str> {
    all.iter().find(|it| it.0 == name).map(|it| it.1)
}

fn hls(text: &str, base: &Url) -> Result<List, Trouble> {
    let lines = || text.lines().map(str::trim).filter(|line| !line.is_empty());
    if lines().any(is_locked) {
        return Err(Trouble::Protected);
    }
    if !lines().any(|line| line.starts_with("#EXT-X-STREAM-INF:")) {
        return pieces(lines(), base).map(List::Pieces);
    }
    // Sounds by group: the one that the author prefers.
    let mut sounds: Vec<(&str, bool, Option<&str>)> = Vec::new();
    for line in lines() {
        let Some(rest) = line.strip_prefix("#EXT-X-MEDIA:") else {
            continue;
        };
        let all = attributes(rest);
        if get(&all, "TYPE") != Some("AUDIO") {
            continue;
        }
        let group = get(&all, "GROUP-ID").ok_or(Trouble::Broken)?;
        let first = get(&all, "DEFAULT") == Some("YES");
        match sounds.iter_mut().find(|it| it.0 == group) {
            Some(known) if first && !known.1 => *known = (group, true, get(&all, "URI")),
            Some(_) => {}
            None => sounds.push((group, first, get(&all, "URI"))),
        }
    }
    let mut qualities = Vec::<Quality>::new();
    let mut unknown = false;
    let mut told = None;
    for line in lines() {
        if let Some(rest) = line.strip_prefix("#EXT-X-STREAM-INF:") {
            told = Some(attributes(rest));
            continue;
        }
        if line.starts_with('#') {
            continue;
        }
        let Some(all) = told.take() else { continue };
        let codecs = get(&all, "CODECS");
        if codecs.is_some_and(|codecs| !is_known(codecs)) {
            unknown = true;
            continue;
        }
        let size = get(&all, "RESOLUTION").and_then(|it| it.split_once(['x', 'X']));
        let size = size.and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)));
        // Only sound.
        if size.is_none() && codecs.is_some_and(|it| !it.contains("avc")) {
            continue;
        }
        let number = |name| get(&all, name).and_then(|it| it.parse::<u64>().ok());
        let average = number("AVERAGE-BANDWIDTH").filter(|&it| it > 0);
        let sound = get(&all, "AUDIO").map(|group| {
            let found = sounds.iter().find(|it| it.0 == group);
            // Without an address it comes with the picture.
            found.ok_or(Trouble::Broken).map(|it| it.2)
        });
        let sound = sound.transpose()?.flatten();
        let (width, height) = size.unwrap_or((0, 0));
        qualities.push(Quality {
            width,
            height,
            bits: average.or(number("BANDWIDTH")).unwrap_or(0),
            is_average: average.is_some(),
            place: Place::Lists {
                picture: join(base, line)?,
                sound: sound.map(|url| join(base, url)).transpose()?,
            },
        });
        if qualities.len() > QUALITIES {
            return Err(Trouble::Broken);
        }
    }
    match (qualities.is_empty(), unknown) {
        (true, true) => Err(Trouble::Unknown),
        (true, false) => Err(Trouble::Broken),
        _ => Ok(List::Qualities(best(qualities))),
    }
}

fn is_locked(line: &str) -> bool {
    let key = ["#EXT-X-KEY:", "#EXT-X-SESSION-KEY:"]
        .iter()
        .find_map(|name| line.strip_prefix(name));
    key.is_some_and(|rest| get(&attributes(rest), "METHOD") != Some("NONE"))
}

/// One of each height, the best one, and the largest height first.
fn best(mut all: Vec<Quality>) -> Vec<Quality> {
    all.sort_by_key(|it| std::cmp::Reverse((it.height, it.bits)));
    all.dedup_by_key(|it| it.height);
    all
}

fn pieces<'a>(lines: impl Iterator<Item = &'a str>, base: &Url) -> Result<Vec<Track>, Trouble> {
    let mut parts = vec![Track::default()];
    let (mut seconds, mut range) = (None, None::<(u64, Option<u64>)>);
    // Where the last range of the same file ended.
    let mut last = (String::new(), 0);
    let mut head: Option<Piece> = None;
    let mut ended = false;
    let mut count = 0;
    let between = |text: &str| {
        let (long, at) = match text.split_once('@') {
            Some((long, at)) => (long, Some(at.parse::<u64>().ok()?)),
            None => (text, None),
        };
        let long = long.parse::<u64>().ok().filter(|&it| it > 0)?;
        (long <= END && at.is_none_or(|at| at <= END)).then_some((long, at))
    };
    for line in lines {
        let after = |name: &str| line.strip_prefix(name);
        if let Some(rest) = after("#EXTINF:") {
            let long: f64 = rest
                .split(',')
                .next()
                .unwrap_or("")
                .trim()
                .parse()
                .map_err(|_| Trouble::Broken)?;
            if !(0. ..=86_400.).contains(&long) {
                return Err(Trouble::Broken);
            }
            seconds = Some(long);
        } else if let Some(rest) = after("#EXT-X-BYTERANGE:") {
            range = Some(between(rest).ok_or(Trouble::Broken)?);
        } else if let Some(rest) = after("#EXT-X-MAP:") {
            let all = attributes(rest);
            let url = join(base, get(&all, "URI").ok_or(Trouble::Broken)?)?;
            let range = match get(&all, "BYTERANGE").map(between) {
                Some(Some((long, at))) => {
                    let from = at.unwrap_or(0);
                    Some((from, from.checked_add(long).ok_or(Trouble::Broken)?))
                }
                Some(None) => return Err(Trouble::Broken),
                None => None,
            };
            let piece = Piece::new(url, range, 0.);
            // Another head means that the picture may have changed.
            let part = parts.last_mut().ok_or(Trouble::Broken)?;
            if head.as_ref() != Some(&piece) && !part.pieces.is_empty() {
                parts.push(Track::default());
            }
            head = Some(piece);
        } else if line == "#EXT-X-DISCONTINUITY" {
            if parts.last().is_some_and(|part| !part.pieces.is_empty()) {
                parts.push(Track::default());
            }
        } else if line == "#EXT-X-ENDLIST" {
            ended = true;
            break;
        } else if line == "#EXT-X-GAP" || line == "#EXT-X-I-FRAMES-ONLY" {
            // A film with holes, or only single pictures.
            return Err(Trouble::Unknown);
        } else if !line.starts_with('#') {
            let url = join(base, line)?;
            let range = match range.take() {
                Some((long, at)) => {
                    let from = match at {
                        Some(at) => at,
                        None if last.0 == url.as_str() => last.1,
                        None => return Err(Trouble::Broken),
                    };
                    let end = from.checked_add(long).ok_or(Trouble::Broken)?;
                    last = (url.as_str().to_owned(), end);
                    Some((from, end))
                }
                None => None,
            };
            let part = parts.last_mut().ok_or(Trouble::Broken)?;
            if part.pieces.is_empty() {
                part.pieces.extend(head.clone());
            }
            let long = seconds.take().ok_or(Trouble::Broken)?;
            part.pieces.push(Piece::new(url, range, long));
            count += 1;
            if count > PIECES {
                return Err(Trouble::Broken);
            }
        }
    }
    parts.retain(|part| !part.pieces.is_empty());
    match (ended, parts.is_empty()) {
        // A broadcast that still goes on.
        (false, _) => Err(Trouble::Live),
        (_, true) => Err(Trouble::Broken),
        _ => Ok(parts),
    }
}

/// Puts the picture and its own sound together, part by part.
pub fn pair(pictures: Vec<Track>, sounds: Option<Vec<Track>>) -> Result<Vec<Part>, Trouble> {
    let Some(sounds) = sounds else {
        let alone = |picture| Part {
            picture,
            sound: None,
        };
        return Ok(pictures.into_iter().map(alone).collect());
    };
    if sounds.len() != pictures.len() {
        return Err(Trouble::Unknown);
    }
    let both = pictures.into_iter().zip(sounds);
    let part = |(picture, sound)| Part {
        picture,
        sound: Some(sound),
    };
    Ok(both.map(part).collect())
}

// DASH

type Node<'a> = roxmltree::Node<'a, 'a>;

/// Such as "PT1H2M3.5S".
fn time(text: &str) -> Option<f64> {
    let mut rest = text.strip_prefix('P')?;
    let (mut total, mut clock) = (0., false);
    while !rest.is_empty() {
        if let Some(after) = rest.strip_prefix('T') {
            (rest, clock) = (after, true);
            continue;
        }
        let end = rest.find(|it: char| !it.is_ascii_digit() && it != '.')?;
        let value: f64 = rest[..end].parse().ok()?;
        total += value
            * match (rest[end..].chars().next()?, clock) {
                ('D', false) => 86_400.,
                ('H', true) => 3_600.,
                ('M', true) => 60.,
                ('S', true) => 1.,
                _ => return None,
            };
        rest = &rest[end + 1..];
    }
    Some(total).filter(|&it| it > 0. && it < 1e7)
}

fn children<'a>(node: Node<'a>, name: &'static str) -> impl Iterator<Item = Node<'a>> {
    node.children()
        .filter(move |it| it.tag_name().name() == name)
}

fn child<'a>(node: Node<'a>, name: &'static str) -> Option<Node<'a>> {
    children(node, name).next()
}

fn dash(text: &str, base: &Url) -> Result<Vec<Quality>, Trouble> {
    // Refuses documents that define names of their own, which could grow without end.
    let document = roxmltree::Document::parse(text).map_err(|_| Trouble::Broken)?;
    let root = document.root_element();
    if root.tag_name().name() != "MPD" {
        return Err(Trouble::Unknown);
    }
    let locked = |node: Node| node.tag_name().name() == "ContentProtection";
    if root.descendants().any(locked) {
        return Err(Trouble::Protected);
    }
    if root.attribute("type") == Some("dynamic") {
        return Err(Trouble::Live);
    }
    let mut periods = children(root, "Period");
    let (Some(period), None) = (periods.next(), periods.next()) else {
        // Several films in a row, usually with advertisements between them.
        return Err(Trouble::Unknown);
    };
    let whole = period
        .attribute("duration")
        .or(root.attribute("mediaPresentationDuration"));
    let seconds = whole.and_then(time).ok_or(Trouble::Broken)?;
    let base = below(&below(base, root)?, period)?;
    let (mut pictures, mut sounds, mut unknown) = (Vec::new(), Vec::new(), false);
    let mut room = ROOM;
    for set in children(period, "AdaptationSet") {
        let near = below(&base, set)?;
        let mut group = Vec::new();
        for one in children(set, "Representation") {
            let own = |name: &str| one.attribute(name).or(set.attribute(name));
            let kind = own("mimeType").unwrap_or("");
            let codecs = own("codecs").unwrap_or("");
            let is_picture = kind == "video/mp4";
            if !is_picture && kind != "audio/mp4" || codecs.is_empty() || !is_known(codecs) {
                unknown |= kind.starts_with("video/") || kind.starts_with("audio/");
                continue;
            }
            let number = |name| own(name).and_then(|it| it.parse::<u64>().ok()).unwrap_or(0);
            let size = |name| u32::try_from(number(name)).unwrap_or(0);
            let track = track(set, one, &below(&near, one)?, seconds)?;
            let used = |it: &Piece| it.url.len() + size_of::<Piece>();
            let used = track.pieces.iter().map(used).sum();
            room = room.checked_sub(used).ok_or(Trouble::Broken)?;
            let (width, height, bits) = (size("width"), size("height"), number("bandwidth"));
            if is_picture {
                pictures.push((width, height, bits, track));
            } else {
                group.push((bits, track));
            }
            if pictures.len() + group.len() > QUALITIES {
                return Err(Trouble::Broken);
            }
        }
        // The first one with sound is what the page plays without being told otherwise.
        if sounds.is_empty() {
            sounds = group;
        }
    }
    if pictures.is_empty() {
        return Err(match unknown {
            true => Trouble::Unknown,
            false => Trouble::Broken,
        });
    }
    if sounds.is_empty() && unknown {
        // It would be silent, and nobody would expect that.
        return Err(Trouble::Unknown);
    }
    let sound = sounds.into_iter().max_by_key(|it| it.0);
    let all = pictures
        .into_iter()
        .map(|(width, height, bits, picture)| Quality {
            width,
            height,
            bits: bits + sound.as_ref().map_or(0, |it| it.0),
            is_average: false,
            place: Place::Here(vec![Part {
                picture,
                sound: sound.as_ref().map(|it| it.1.clone()),
            }]),
        });
    Ok(best(all.collect()))
}

fn below(base: &Url, node: Node) -> Result<Url, Trouble> {
    match child(node, "BaseURL").and_then(|it| it.text()) {
        Some(to) => join(base, to),
        None => Ok(base.clone()),
    }
}

fn track(set: Node, one: Node, base: &Url, seconds: f64) -> Result<Track, Trouble> {
    if let Some(track) = template(set, one, base, seconds)? {
        return Ok(track);
    }
    let range = |node: Node, name: &str| -> Result<_, Trouble> {
        match node.attribute(name) {
            Some(text) => {
                let (from, to) = text.split_once('-').ok_or(Trouble::Broken)?;
                let both = from
                    .trim()
                    .parse::<u64>()
                    .ok()
                    .zip(to.trim().parse::<u64>().ok());
                let (from, to) = both
                    .filter(|(from, to)| to >= from && *to < END)
                    .ok_or(Trouble::Broken)?;
                Ok(Some((from, to.checked_add(1).ok_or(Trouble::Broken)?)))
            }
            None => Ok(None),
        }
    };
    let Some(list) = child(one, "SegmentList").or(child(set, "SegmentList")) else {
        // One file with everything in it.
        return Ok(Track {
            pieces: vec![Piece::new(base.clone(), None, seconds)],
            is_whole: true,
        });
    };
    let mut pieces = Vec::new();
    if let Some(head) = child(list, "Initialization") {
        let url = join(base, head.attribute("sourceURL").unwrap_or(""))?;
        pieces.push(Piece::new(url, range(head, "range")?, 0.));
    }
    let count = children(list, "SegmentURL").count();
    if count == 0 || count > PIECES {
        return Err(Trouble::Broken);
    }
    for it in children(list, "SegmentURL") {
        let url = join(base, it.attribute("media").unwrap_or(""))?;
        let range = range(it, "mediaRange")?;
        pieces.push(Piece::new(url, range, seconds / count as f64));
    }
    Ok(Track {
        pieces,
        is_whole: false,
    })
}

fn template(set: Node, one: Node, base: &Url, seconds: f64) -> Result<Option<Track>, Trouble> {
    let (own, common) = (child(one, "SegmentTemplate"), child(set, "SegmentTemplate"));
    if own.or(common).is_none() {
        return Ok(None);
    }
    let says = |name: &str| {
        let own = own.and_then(|it| it.attribute(name));
        own.or_else(|| common.and_then(|it| it.attribute(name)))
    };
    let number = |name: &str, usual: u64| match says(name) {
        Some(text) => text.parse::<u64>().map_err(|_| Trouble::Broken),
        None => Ok(usual),
    };
    let id = one.attribute("id").unwrap_or("");
    let bits = one.attribute("bandwidth").unwrap_or("");
    let fill = |pattern: &str, count: u64, time: u64| {
        filled(pattern, id, bits, count, time).ok_or(Trouble::Broken)
    };
    let media = says("media").ok_or(Trouble::Unknown)?;
    let scale = number("timescale", 1)?;
    if scale == 0 {
        return Err(Trouble::Broken);
    }
    let first = number("startNumber", 1)?;
    let mut pieces = Vec::new();
    if let Some(head) = says("initialization") {
        pieces.push(Piece::new(join(base, &fill(head, 0, 0)?)?, None, 0.));
    }
    let line = own.and_then(|it| child(it, "SegmentTimeline"));
    let line = line.or_else(|| common.and_then(|it| child(it, "SegmentTimeline")));
    let mut add = |count: u64, time: u64, long: f64| {
        if pieces.len() > PIECES {
            return Err(Trouble::Broken);
        }
        let number = first.checked_add(count).ok_or(Trouble::Broken)?;
        let url = join(base, &fill(media, number, time)?)?;
        pieces.push(Piece::new(url, None, long));
        Ok(())
    };
    if let Some(line) = line {
        let end = number("presentationTimeOffset", 0)? as f64 + seconds * scale as f64;
        let (mut count, mut time) = (0, 0u64);
        for run in children(line, "S") {
            let get = |name: &str| run.attribute(name).map(str::parse::<i64>).transpose();
            let (at, long, again) = (get("t"), get("d"), get("r"));
            let (Ok(at), Ok(Some(long)), Ok(again)) = (at, long, again) else {
                return Err(Trouble::Broken);
            };
            let long = u64::try_from(long)
                .ok()
                .filter(|&it| it > 0)
                .ok_or(Trouble::Broken)?;
            if let Some(at) = at {
                time = u64::try_from(at).map_err(|_| Trouble::Broken)?;
            }
            let again = again.unwrap_or(0);
            let mut done = 0;
            // A negative number means: until the end.
            while done <= again || again < 0 && (time as f64) < end {
                add(count, time, long as f64 / scale as f64)?;
                time = time.checked_add(long).ok_or(Trouble::Broken)?;
                count += 1;
                done += 1;
            }
        }
    } else {
        let long = number("duration", 0)?;
        if long == 0 {
            // One piece with a name made from the pattern.
            add(0, 0, seconds)?;
        } else {
            let each = long as f64 / scale as f64;
            // The time is often rounded, so a tiny rest is none.
            let count = (seconds / each - 0.01).ceil().max(1.);
            if count > PIECES as f64 {
                return Err(Trouble::Broken);
            }
            for index in 0..count as u64 {
                add(index, index.checked_mul(long).ok_or(Trouble::Broken)?, each)?;
            }
        }
    }
    Ok(Some(Track {
        pieces,
        is_whole: false,
    }))
}

/// Puts numbers into a pattern such as "$RepresentationID$/$Number%05d$.m4s".
fn filled(pattern: &str, id: &str, bits: &str, number: u64, time: u64) -> Option<String> {
    let mut text = String::new();
    let mut parts = pattern.split('$');
    text += parts.next()?;
    loop {
        let Some(name) = parts.next() else {
            return Some(text);
        };
        let (name, width) = match name.split_once("%0") {
            Some((name, width)) => (name, width.strip_suffix('d')?.parse().ok()?),
            None => (name, 0usize),
        };
        if width > 30 {
            return None;
        }
        match name {
            "" => text += "$",
            "RepresentationID" => text += id,
            "Bandwidth" => text += bits,
            "Number" => text += &format!("{number:0width$}"),
            "Time" => text += &format!("{time:0width$}"),
            _ => return None,
        }
        text += parts.next()?;
    }
}

/// How long it plays.
pub fn seconds(parts: &[Part]) -> f64 {
    let pieces = parts.iter().flat_map(|part| &part.picture.pieces);
    let total: f64 = pieces.map(|piece| piece.seconds).sum();
    debug_assert!(total * (SECOND as f64) < i64::MAX as f64);
    total
}

/// For the fuzzer, see `fuzz/README.md`. Not in any normal build.
#[cfg(fuzzing)]
pub fn fuzz(text: &str) {
    if let Ok(List::Qualities(all)) = read(text, "https://a.example/films/list") {
        for quality in all {
            if let Place::Here(parts) = quality.place {
                let _ = seconds(&parts);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const AT: &str = "https://a.example/films/one/list.m3u8?key=1";

    fn both(text: &str) -> Vec<Quality> {
        match read(text, AT).unwrap() {
            List::Qualities(all) => all,
            List::Pieces(_) => panic!("pieces"),
        }
    }

    #[test]
    fn qualities_are_found() {
        let all = both(
            "#EXTM3U\n#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"a\",NAME=\"Other, one\",URI=\"b.m3u8\"\n\
             #EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"a\",NAME=\"Main\",DEFAULT=YES,URI=\"a.m3u8\"\n\
             #EXT-X-STREAM-INF:BANDWIDTH=900000,RESOLUTION=640x360,CODECS=\"avc1.4d401e,mp4a.40.2\",AUDIO=\"a\"\n360.m3u8\n\
             #EXT-X-STREAM-INF:BANDWIDTH=5000000,AVERAGE-BANDWIDTH=4000000,RESOLUTION=1920x1080,AUDIO=\"a\"\n/x/1080.m3u8\n\
             #EXT-X-STREAM-INF:BANDWIDTH=100,RESOLUTION=640x360\nworse.m3u8\n\
             #EXT-X-STREAM-INF:BANDWIDTH=9,RESOLUTION=3840x2160,CODECS=\"hvc1.1\"\n4k.m3u8\n\
             #EXT-X-STREAM-INF:BANDWIDTH=9,CODECS=\"mp4a.40.2\"\nsound.m3u8\n",
        );
        let short: Vec<_> = all
            .iter()
            .map(|it| (it.height, it.bits, it.is_average))
            .collect();
        assert_eq!(short, [(1080, 4_000_000, true), (360, 900_000, false)]);
        let Place::Lists { picture, sound } = &all[0].place else {
            panic!()
        };
        assert_eq!(picture.as_str(), "https://a.example/x/1080.m3u8");
        assert_eq!(
            sound.as_ref().unwrap().as_str(),
            "https://a.example/films/one/a.m3u8"
        );
    }

    fn list(text: &str) -> Result<Vec<Track>, Trouble> {
        match read(&format!("#EXTM3U\n{text}"), AT)? {
            List::Pieces(parts) => Ok(parts),
            List::Qualities(_) => panic!("qualities"),
        }
    }

    #[test]
    fn pieces_are_found() {
        let parts = list(
            "#EXT-X-MAP:URI=\"head.mp4\"\n#EXTINF:4,\n1.m4s\n#EXTINF:3.5,x\n2.m4s\n\
             #EXT-X-DISCONTINUITY\n#EXTINF:1,\n3.m4s\n#EXT-X-ENDLIST\n",
        )
        .unwrap();
        let names = |part: &Track| {
            let name = |it: &Piece| it.url.rsplit('/').next().unwrap().to_owned();
            part.pieces.iter().map(name).collect::<Vec<_>>()
        };
        assert_eq!(parts.len(), 2);
        assert_eq!(names(&parts[0]), ["head.mp4", "1.m4s", "2.m4s"]);
        assert_eq!(names(&parts[1]), ["head.mp4", "3.m4s"]);
        let parts = list(
            "#EXTINF:4,\n#EXT-X-BYTERANGE:100@50\na.ts\n#EXTINF:4,\n#EXT-X-BYTERANGE:10\na.ts\n#EXT-X-ENDLIST",
        )
        .unwrap();
        let ranges: Vec<_> = parts[0].pieces.iter().map(|it| it.range).collect();
        assert_eq!(ranges, [Some((50, 150)), Some((150, 160))]);
    }

    #[test]
    fn what_dash_must_not_or_cannot_save_is_refused() {
        for (text, why) in [
            (
                "#EXT-X-KEY:METHOD=AES-128,URI=\"k\"\n#EXTINF:1,\na.ts\n#EXT-X-ENDLIST",
                Trouble::Protected,
            ),
            (
                "#EXT-X-KEY:METHOD=SAMPLE-AES\n#EXTINF:1,\na.ts\n#EXT-X-ENDLIST",
                Trouble::Protected,
            ),
            (
                "#EXT-X-KEY:URI=\"k\"\n#EXTINF:1,\na.ts\n#EXT-X-ENDLIST",
                Trouble::Protected,
            ),
            ("#EXTINF:1,\na.ts\n", Trouble::Live),
            (
                "#EXTINF:1,\nfile:///c:/x.ts\n#EXT-X-ENDLIST",
                Trouble::Unknown,
            ),
            (
                "#EXTINF:1,\nhttp://a.example/x.ts\n#EXT-X-ENDLIST",
                Trouble::Unknown,
            ),
            (
                "#EXTINF:1,\nhttps://me:word@a.example/x.ts\n#EXT-X-ENDLIST",
                Trouble::Unknown,
            ),
            ("#EXTINF:-1,\na.ts\n#EXT-X-ENDLIST", Trouble::Broken),
            ("#EXTINF:nan,\na.ts\n#EXT-X-ENDLIST", Trouble::Broken),
            ("a.ts\n#EXT-X-ENDLIST", Trouble::Broken),
            ("#EXT-X-ENDLIST", Trouble::Broken),
            (
                "#EXTINF:1,\n#EXT-X-BYTERANGE:18446744073709551615@9\na.ts\n#EXT-X-ENDLIST",
                Trouble::Broken,
            ),
        ] {
            assert_eq!(list(text), Err(why), "{text}");
        }
        assert_eq!(
            list("#EXT-X-KEY:METHOD=NONE\n#EXTINF:1,\na.ts\n#EXT-X-ENDLIST").map(|it| it.len()),
            Ok(1)
        );
    }

    fn mpd(inside: &str) -> Result<Vec<Quality>, Trouble> {
        let text = format!(
            "<?xml version=\"1.0\"?><MPD xmlns=\"urn:mpeg:dash:schema:mpd:2011\" type=\"static\" \
             mediaPresentationDuration=\"PT0H0M10.0S\"><Period>{inside}</Period></MPD>"
        );
        match read(&text, "https://a.example/v/x.mpd")? {
            List::Qualities(all) => Ok(all),
            List::Pieces(_) => panic!("pieces"),
        }
    }

    fn urls(track: &Track) -> Vec<&str> {
        let at = "https://a.example/v/".len();
        track.pieces.iter().map(|it| &it.url[at..]).collect()
    }

    #[test]
    fn a_manifest_is_read() {
        let all = mpd(
            "<AdaptationSet mimeType=\"video/mp4\" codecs=\"avc1.4d401e\"><SegmentTemplate \
             timescale=\"10\" duration=\"40\" startNumber=\"3\" initialization=\"$RepresentationID$/i.mp4\" \
             media=\"$RepresentationID$/$Number%03d$.m4s\"/><Representation id=\"s\" height=\"360\" \
             width=\"640\" bandwidth=\"100\"/><Representation id=\"l\" height=\"720\" bandwidth=\"300\"/>\
             </AdaptationSet><AdaptationSet mimeType=\"audio/mp4\" codecs=\"mp4a.40.2\"><SegmentTemplate \
             timescale=\"1\" media=\"a$Time$.m4s\" initialization=\"a.mp4\"><SegmentTimeline><S t=\"0\" d=\"4\" \
             r=\"-1\"/></SegmentTimeline></SegmentTemplate><Representation id=\"a\" bandwidth=\"20\"/>\
             </AdaptationSet>",
        )
        .unwrap();
        assert_eq!(all.len(), 2);
        assert_eq!((all[0].height, all[0].bits), (720, 320));
        let Place::Here(parts) = &all[1].place else {
            panic!()
        };
        assert_eq!(
            urls(&parts[0].picture),
            ["s/i.mp4", "s/003.m4s", "s/004.m4s", "s/005.m4s"]
        );
        let sound = parts[0].sound.as_ref().unwrap();
        assert_eq!(urls(sound), ["a.mp4", "a0.m4s", "a4.m4s", "a8.m4s"]);
    }

    #[test]
    fn manifests_that_dash_must_not_or_cannot_save_are_refused() {
        let video = "mimeType=\"video/mp4\" codecs=\"avc1.4d401e\"";
        let one = format!(
            "<AdaptationSet {video}><Representation id=\"a\"><BaseURL>a.mp4</BaseURL></Representation></AdaptationSet>"
        );
        assert!(
            matches!(&mpd(&one).unwrap()[0].place, Place::Here(parts) if parts[0].picture.is_whole)
        );
        for (inside, why) in [
            (
                format!(
                    "<AdaptationSet {video}><ContentProtection/><Representation/></AdaptationSet>"
                ),
                Trouble::Protected,
            ),
            (one.replace("avc1.4d401e", "vp09.00"), Trouble::Unknown),
            (one.replace("a.mp4", "file:///c:/a.mp4"), Trouble::Unknown),
            (
                format!(
                    "{one}<AdaptationSet mimeType=\"audio/webm\" codecs=\"opus\"><Representation/></AdaptationSet>"
                ),
                Trouble::Unknown,
            ),
            (
                format!(
                    "<AdaptationSet {video}><SegmentTemplate duration=\"1\" timescale=\"4294967295\" media=\"$Number$\"/><Representation/></AdaptationSet>"
                ),
                Trouble::Broken,
            ),
            (
                format!(
                    "<AdaptationSet {video}><SegmentTemplate timescale=\"1\" media=\"$Time$\"><SegmentTimeline><S d=\"1\" r=\"99999999\"/></SegmentTimeline></SegmentTemplate><Representation/></AdaptationSet>"
                ),
                Trouble::Broken,
            ),
            (
                format!(
                    "<AdaptationSet {video}><SegmentTemplate duration=\"1\" media=\"$Number%099999999d$\"/><Representation/></AdaptationSet>"
                ),
                Trouble::Broken,
            ),
        ] {
            assert_eq!(mpd(&inside), Err(why), "{inside}");
        }
        let growing = "<!DOCTYPE a [<!ENTITY b \"xxxx\">]><MPD>&b;</MPD>";
        assert_eq!(
            read(growing, "https://a.example/").map(|_| ()),
            Err(Trouble::Broken)
        );
    }

    #[test]
    fn times_are_read() {
        assert_eq!(time("PT1H2M3.5S"), Some(3723.5));
        assert_eq!(time("P1DT1S"), Some(86_401.));
        for bad in ["", "P", "PT", "1", "PT5", "PTS", "PT-1S", "P1S"] {
            assert_eq!(time(bad), None, "{bad}");
        }
    }

    #[test]
    fn a_small_list_cannot_fill_the_memory() {
        let one = |id: usize| {
            format!("<Representation id=\"{id}\" bandwidth=\"1\" codecs=\"avc1.4d401e\"/>")
        };
        let list = |qualities: usize| {
            format!(
                "<MPD type=\"static\" mediaPresentationDuration=\"PT9H\"><Period>
                 <AdaptationSet mimeType=\"video/mp4\"><SegmentTemplate media=\"{}$Number$\">
                 <SegmentTimeline><S d=\"1\" r=\"30000\"/></SegmentTimeline></SegmentTemplate>
                 {}</AdaptationSet></Period></MPD>",
                "a".repeat(200),
                (0..qualities).map(one).collect::<String>()
            )
        };
        let read = |qualities| read(&list(qualities), "https://a.example/");
        assert!(read(2).is_ok());
        assert!(read(150) == Err(Trouble::Broken));
        let long = format!(
            "#EXTM3U\n#EXTINF:1,\n{}\n#EXT-X-ENDLIST\n",
            "a".repeat(9000)
        );
        assert_eq!(
            super::read(&long, "https://a.example/"),
            Err(Trouble::Broken)
        );
    }
}
