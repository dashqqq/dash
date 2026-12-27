//! `bench films`: "Save this video" on pages that really play one, and on streams that dash
//! must refuse or that go wrong.

use std::{
    collections::{HashMap, HashSet},
    io::{BufRead, BufReader, Write},
    net::{TcpListener, TcpStream},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    thread,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, ensure};

use crate::{
    Dash,
    downloads::{Place, end_and_keep},
    film::{self, Bit, What},
    keep::Log,
    leave::{Checks, print},
    private::Scan,
};

const SECONDS: i64 = 60;
const PIECE: i64 = 2;

/// Plays pieces as most players do: it asks for a list, and gives the pieces to the browser.
const PLAYER: &str = r#"<!doctype html><title>TITLE</title>
<video style="width:640px;height:360px" muted controls></video><script>
const video = document.querySelector('video');
(async () => {
    for (const list of LISTS) await fetch(list).then(it => it.text());
    const source = new MediaSource();
    video.src = URL.createObjectURL(source);
    await new Promise(done => source.addEventListener('sourceopen', done, { once: true }));
    source.duration = SECONDS;
    const both = [['video/mp4; codecs="avc1.4d401e"', 'picture'], ['audio/mp4; codecs="mp4a.40.2"', 'sound']];
    for (const [buffer, name] of both.map(([kind, name]) => [source.addSourceBuffer(kind), name])) {
        for (const piece of ['head', 0, 1]) {
            const bytes = await fetch(`/plays/${name}/${piece}`).then(it => it.arrayBuffer());
            buffer.appendBuffer(bytes);
            await new Promise(done => buffer.addEventListener('updateend', done, { once: true }));
        }
    }
    await video.play();
    document.title = 'TITLE plays';
})().catch(error => document.title = 'failed: ' + error);
</script>"#;

const PLAIN: &str = r#"<!doctype html><title>TITLE</title>
<video style="width:640px;height:360px" muted controls autoplay src="SOURCE"></video><script>
const video = document.querySelector('video');
video.addEventListener('playing', () => document.title = 'TITLE plays', { once: true });
video.addEventListener('error', () => document.title = 'failed: ' + video.error.message);
</script>"#;

/// Everything that the server can send.
struct Shelf {
    files: HashMap<String, Vec<u8>>,
    /// Every request: the path, the range, the cookies.
    asked: Mutex<Vec<(String, String, String)>>,
    /// Pieces that fail once, and those that did.
    failed: Mutex<HashSet<String>>,
}

fn list(pieces: usize, head: Option<&str>, name: &str, more: &str) -> Vec<u8> {
    let mut text = "#EXTM3U\n#EXT-X-VERSION:7\n#EXT-X-TARGETDURATION:3\n".to_owned();
    text += more;
    if let Some(head) = head {
        text += &format!("#EXT-X-MAP:URI=\"{head}\"\n");
    }
    for piece in 0..pieces {
        text += &format!(
            "#EXTINF:{PIECE}.0,\n{}\n",
            name.replace('#', &piece.to_string())
        );
    }
    (text + "#EXT-X-ENDLIST\n").into_bytes()
}

impl Shelf {
    fn new(folder: &Path) -> Result<(Self, Vec<Bit>)> {
        let mut files = HashMap::new();
        let at = |name: &str| folder.join(name);
        film::make(&at("both.mp4"), What::Both, false, SECONDS, 360)?;
        let bits = film::bits(&at("both.mp4"))?;
        files.insert("/film.mp4".into(), std::fs::read(at("both.mp4"))?);
        let pieces = film::stream(&bits, PIECE);
        let count = pieces.len();
        for (number, piece) in pieces.into_iter().enumerate() {
            files.insert(format!("/ts/{number}.ts"), piece);
        }
        for (name, what) in [("picture", What::Picture), ("sound", What::Sound)] {
            film::make(&at(name), what, true, SECONDS, 360).or_else(|_| {
                // Windows goes by the ending.
                let path = at(&format!("{name}.mp4"));
                film::make(&path, what, true, SECONDS, 360)
            })?;
            let path = [at(name), at(&format!("{name}.mp4"))];
            let path = path.iter().find(|it| it.exists()).context("no film")?;
            let (head, pieces) = film::cut(&std::fs::read(path)?, PIECE as u64)?;
            let whole = [head.clone(), pieces.concat()].concat();
            files.insert(format!("/one/{name}.mp4"), whole);
            files.insert(format!("/plays/{name}/head"), head);
            files.insert(
                format!("/two/{name}.m3u8"),
                list(
                    pieces.len(),
                    Some(&format!("/plays/{name}/head")),
                    &format!("/plays/{name}/#"),
                    "",
                ),
            );
            for (number, piece) in pieces.into_iter().enumerate() {
                files.insert(format!("/plays/{name}/{number}"), piece);
            }
        }
        let master = |list: &str, more: &str| {
            let text = format!(
                "#EXTM3U\n{more}#EXT-X-STREAM-INF:BANDWIDTH=900000,AVERAGE-BANDWIDTH=200000,\
                 RESOLUTION=640x360,CODECS=\"avc1.4d401e,mp4a.40.2\"{}\n{list}\n\
                 #EXT-X-STREAM-INF:BANDWIDTH=100000,RESOLUTION=320x180\nsmall.m3u8\n",
                if more.is_empty() { "" } else { ",AUDIO=\"s\"" }
            );
            text.into_bytes()
        };
        let sound =
            "#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"s\",NAME=\"One\",DEFAULT=YES,URI=\"sound.m3u8\"\n";
        files.insert("/two/master.m3u8".into(), master("picture.m3u8", sound));
        files.insert("/ts/master.m3u8".into(), master("all.m3u8", ""));
        let mut ts = |name: &str, piece: &str, more: &str| {
            files.insert(format!("/ts/{name}.m3u8"), list(count, None, piece, more));
        };
        ts("all", "/ts/#.ts", "");
        ts("slow", "/slow/ts/#.ts", "");
        ts("shaky", "/shaky/ts/#.ts", "");
        ts("cookie", "/ts/#.ts?key=now", "");
        ts(
            "locked",
            "/ts/#.ts",
            "#EXT-X-KEY:METHOD=AES-128,URI=\"/key\"\n",
        );
        ts(
            "drm",
            "/ts/#.ts",
            "#EXT-X-KEY:METHOD=SAMPLE-AES,KEYFORMAT=\"com.widevine\",URI=\"data:x\"\n",
        );
        ts("gone", "/late/#.ts", "");
        ts("noise", "/noise/#.ts", "");
        let live = list(count, None, "/ts/#.ts", "");
        let live = String::from_utf8(live)?.replace("#EXT-X-ENDLIST\n", "");
        files.insert("/ts/live.m3u8".into(), live.into());
        for piece in (0..count).filter(|it| *it != 7) {
            let same = files[&format!("/ts/{piece}.ts")].clone();
            files.insert(format!("/late/{piece}.ts"), same);
        }
        for piece in 0..count {
            let noise = (0..60_000u32).map(|it| (it.wrapping_mul(2_654_435_761) >> 13) as u8);
            files.insert(format!("/noise/{piece}.ts"), noise.collect());
        }
        let manifest = |protection: &str| {
            format!(
                "<?xml version=\"1.0\"?><MPD xmlns=\"urn:mpeg:dash:schema:mpd:2011\" type=\"static\" \
                 mediaPresentationDuration=\"PT{SECONDS}S\"><Period>\
                 <AdaptationSet mimeType=\"video/mp4\">{protection}<SegmentTemplate timescale=\"1\" \
                 duration=\"{PIECE}\" startNumber=\"0\" initialization=\"/plays/$RepresentationID$/head\" \
                 media=\"/plays/$RepresentationID$/$Number$\"/><Representation id=\"picture\" \
                 codecs=\"avc1.4d401e\" width=\"640\" height=\"360\" bandwidth=\"200000\"/></AdaptationSet>\
                 <AdaptationSet mimeType=\"audio/mp4\"><Representation id=\"sound\" codecs=\"mp4a.40.2\" \
                 bandwidth=\"96000\"><BaseURL>/one/sound.mp4</BaseURL></Representation></AdaptationSet>\
                 </Period></MPD>"
            )
            .into_bytes()
        };
        files.insert("/dash.mpd".into(), manifest(""));
        let locked = "<ContentProtection schemeIdUri=\"urn:uuid:edef8ba9\"/>";
        files.insert("/locked.mpd".into(), manifest(locked));
        let shelf = Self {
            files,
            asked: Mutex::default(),
            failed: Mutex::default(),
        };
        Ok((shelf, bits))
    }

    fn page(&self, path: &str) -> Option<String> {
        let (kind, rest) = path.trim_start_matches('/').split_once("/at/")?;
        let title = rest.split(['/', '.']).collect::<Vec<_>>().join(" ");
        Some(match kind {
            "mse" => PLAYER
                .replace("LISTS", &format!("['/{rest}']"))
                .replace("SECONDS", &SECONDS.to_string())
                .replace("TITLE", &title),
            "plain" => PLAIN
                .replace("SOURCE", &format!("/{rest}"))
                .replace("TITLE", &title),
            _ => return None,
        })
    }

    fn answer(&self, stream: TcpStream) -> std::io::Result<()> {
        let mut lines = BufReader::new(stream.try_clone()?);
        let mut stream = stream;
        loop {
            let mut first = String::new();
            if lines.read_line(&mut first)? == 0 {
                return Ok(());
            }
            let (mut range, mut cookies) = (String::new(), String::new());
            loop {
                let mut line = String::new();
                if lines.read_line(&mut line)? < 3 {
                    break;
                }
                if let Some((name, value)) = line.split_once(':') {
                    match name.to_ascii_lowercase().as_str() {
                        "range" => range = value.trim().to_owned(),
                        "cookie" => cookies = value.trim().to_owned(),
                        _ => {}
                    }
                }
            }
            let path = first.split(' ').nth(1).unwrap_or_default().to_owned();
            let bare = path.split('?').next().unwrap_or_default().to_owned();
            let entry = (path.clone(), range.clone(), cookies);
            self.asked.lock().unwrap().push(entry);
            // A stream from elsewhere, and how long it is: "/mse/at/x?SECONDS,ADDRESS".
            let public = path.split_once('?').and_then(|it| it.1.split_once(','));
            let public = public.and_then(|(seconds, list)| {
                let page = self.page(&bare)?;
                let from = page.find("const list of [")? + 15;
                let to = from + page[from..].find(']')?;
                let page = format!("{}'{list}'{}", &page[..from], &page[to..]);
                let long = format!("duration = {SECONDS};");
                Some(page.replace(&long, &format!("duration = {seconds};")))
            });
            if let Some(page) = public.or_else(|| self.page(&bare)) {
                write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\n\
                     Set-Cookie: strict=1; Path=/; SameSite=Strict; HttpOnly\r\n\
                     Set-Cookie: elsewhere=1; Path=/mse\r\n\r\n{page}",
                    page.len()
                )?;
                continue;
            }
            let (slow, shaky) = (bare.starts_with("/slow/"), bare.starts_with("/shaky/"));
            let name = bare
                .trim_start_matches("/slow")
                .trim_start_matches("/shaky");
            let Some(body) = self.files.get(name) else {
                write!(
                    stream,
                    "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n"
                )?;
                continue;
            };
            let first_time = shaky && self.failed.lock().unwrap().insert(bare.clone());
            if first_time && bare.ends_with("1.ts") {
                write!(
                    stream,
                    "HTTP/1.1 429 Too Many\r\nRetry-After: 1\r\nContent-Length: 0\r\n\r\n"
                )?;
                continue;
            }
            if first_time && bare.ends_with("2.ts") {
                write!(stream, "HTTP/1.1 503 Busy\r\nContent-Length: 0\r\n\r\n")?;
                continue;
            }
            let whole = body.len();
            let asked = range
                .strip_prefix("bytes=")
                .and_then(|it| it.split_once('-'));
            let from: usize = asked.map_or(0, |it| it.0.parse().unwrap_or(0)).min(whole);
            let to = asked
                .and_then(|it| it.1.parse().ok())
                .map_or(whole, |it: usize| (it + 1).min(whole));
            let head = match asked {
                Some(_) => format!(
                    "206 Partial Content\r\nContent-Range: bytes {from}-{}/{whole}",
                    to.max(1) - 1
                ),
                None => "200 OK".into(),
            };
            let kind = match name.rsplit('.').next() {
                Some("m3u8") => "application/vnd.apple.mpegurl",
                Some("mpd") => "application/dash+xml",
                Some("ts") => "video/mp2t",
                _ => "video/mp4",
            };
            write!(
                stream,
                "HTTP/1.1 {head}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\n\
                 ETag: \"{whole}\"\r\nAccept-Ranges: bytes\r\n\r\n",
                to - from
            )?;
            if first_time {
                // It breaks in the middle.
                stream.write_all(&body[from..from + (to - from) / 2])?;
                return Ok(());
            }
            if slow {
                for some in body[from..to].chunks(4000) {
                    stream.write_all(some)?;
                    thread::sleep(Duration::from_millis(120));
                }
                continue;
            }
            stream.write_all(&body[from..to])?;
        }
    }

    fn serve(self: &Arc<Self>) -> Result<u16> {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let port = listener.local_addr()?.port();
        let shelf = self.clone();
        thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let shelf = shelf.clone();
                thread::spawn(move || shelf.answer(stream));
            }
        });
        Ok(port)
    }

    /// How often each piece with this in its path was asked for.
    fn count(&self, part: &str) -> usize {
        let asked = self.asked.lock().unwrap();
        asked.iter().filter(|it| it.0.contains(part)).count()
    }
}

/// Everything in the folder and below it.
fn files(folder: &Path) -> Result<Vec<PathBuf>> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir(folder)? {
        let path = entry?.path();
        match path.is_dir() {
            true => {
                found.push(path.clone());
                found.extend(files(&path)?);
            }
            false => found.push(path),
        }
    }
    found.sort();
    Ok(found)
}

fn names(folder: &Path) -> Result<String> {
    let names = files(folder)?.into_iter();
    let names = names.map(|it| it.strip_prefix(folder).map(|it| it.display().to_string()));
    Ok(names.collect::<Result<Vec<_>, _>>()?.join(", "))
}

/// Whether every frame is there, unchanged and at its time.
fn compare(path: &Path, bits: &[Bit]) -> Result<String> {
    let found = film::bits(path)?;
    for is_picture in [true, false] {
        let one = |bits: &[Bit]| -> Vec<(i64, Vec<u8>)> {
            let bits = bits.iter().filter(|it| it.is_picture == is_picture);
            bits.map(|it| (it.time, it.bytes.clone())).collect()
        };
        let (mine, right) = (one(&found), one(bits));
        if mine.len() != right.len() {
            return Ok(format!("{} of {} frames", mine.len(), right.len()));
        }
        // Between the clocks of the containers lies less than a tenth of a thousandth.
        for (at, (mine, right)) in mine.iter().zip(&right).enumerate() {
            if (mine.0 - right.0).abs() > 10_000 {
                return Ok(format!("frame {at} at {} and not {}", mine.0, right.0));
            }
            if mine.1 != right.1 {
                return Ok(format!("frame {at} differs"));
            }
        }
    }
    Ok("same".into())
}

struct Test {
    place: Place,
    dash: Dash,
    log: Log,
    port: u16,
    tab: usize,
    file: usize,
}

impl Test {
    fn new(port: u16) -> Result<Self> {
        let place = Place::new()?;
        let (dash, mut log) = place.start(crate::site::serve()?, &[])?;
        log.wait(&dash, "settled")?;
        Ok(Self {
            place,
            dash,
            log,
            port,
            tab: 1,
            file: 0,
        })
    }

    /// Opens a page that plays, and asks dash what there is.
    fn offers(&mut self, page: &str) -> Result<String> {
        self.tab += 1;
        self.dash
            .tell(&format!("open http://127.0.0.1:{}/{page}", self.port))?;
        let found = self.log.wait(&self.dash, "film ")?;
        if found != "film there" {
            return Ok(found);
        }
        self.dash.tell("film")?;
        self.log.wait(&self.dash, "film offers")
    }

    fn save(&mut self, label: &str) -> Result<()> {
        self.file += 1;
        self.dash.tell(&format!("choose {label}"))?;
        let running = format!("file {} running", self.file);
        self.log.wait(&self.dash, &running)?;
        Ok(())
    }

    fn wait(&mut self, phase: &str) -> Result<String> {
        let line = format!("file {} {phase}", self.file);
        let found = self.log.wait_long(&self.dash, &line, 40);
        found.with_context(|| self.dash.own_log())
    }

    fn newest(&self) -> Result<PathBuf> {
        let files = files(&self.place.folder)?;
        let films = files
            .into_iter()
            .filter(|it| it.extension().is_some_and(|it| it == "mp4"));
        let time = |path: &PathBuf| std::fs::metadata(path).and_then(|it| it.modified()).ok();
        films.max_by_key(time).context("no film")
    }

    fn quit(mut self) -> Result<Place> {
        self.dash.tell("quit")?;
        self.dash.ended_within(Duration::from_secs(10))?;
        end_and_keep(self.dash, &self.place.profile.0)?;
        Ok(self.place)
    }
}

/// Saves films of every kind that dash knows.
fn kinds(shelf: &Arc<Shelf>, bits: &[Bit]) -> Result<Checks> {
    let mut checks = Checks::new();
    let mut test = Test::new(shelf.serve()?)?;
    for (name, page, offers, label) in [
        (
            "pieces of the older kind",
            "mse/at/ts/master.m3u8",
            "360 1500000, 180 750000",
            "360p",
        ),
        (
            "picture and sound apart",
            "mse/at/two/master.m3u8",
            "360 1500000, 180 750000",
            "360p",
        ),
        ("a manifest of DASH", "mse/at/dash.mpd", "360 ", "360p"),
        (
            "one list and no choice",
            "mse/at/ts/all.m3u8",
            "0 ",
            "Save the video",
        ),
    ] {
        let found = test.offers(page)?;
        println!("{name}: {found}");
        let right = found.starts_with(&format!("film offers {offers}"));
        ensure!(right, "{name}: {found}\n{}", test.dash.own_log());
        let begin = Instant::now();
        test.save(label)?;
        test.wait("done")?;
        println!("{name}: saved in {:.1} s", begin.elapsed().as_secs_f64());
        let path = test.newest()?;
        checks.push((name, compare(&path, bits)?, "same"));
        let mut mark = path.into_os_string();
        mark.push(":Zone.Identifier");
        let mark = std::fs::read_to_string(mark).unwrap_or_default();
        let marked = mark.contains("ZoneId=3").to_string();
        checks.push(("marked as from the internet", marked, "true"));
    }
    checks.push((
        "nothing is left beside the films",
        names(&test.place.folder)?,
        "dash mpd plays.mp4, ts all m3u8 plays.mp4, ts master m3u8 plays.mp4, \
         two master m3u8 plays.mp4",
    ));
    let strict = shelf.asked.lock().unwrap();
    let pieces = strict.iter().filter(|it| it.0.starts_with("/ts/0.ts"));
    let right = pieces.clone().count() > 0 && pieces.clone().all(|it| it.2 == "strict=1");
    checks.push((
        "cookies as the browser sends them",
        right.to_string(),
        "true",
    ));
    drop(strict);
    // The whole file, over WebView2.
    let found = test.offers("plain/at/film.mp4")?;
    let size = shelf.files["/film.mp4"].len();
    checks.push((
        "a direct file and its size",
        (found == format!("film offers 0 {size}")).to_string(),
        "true",
    ));
    test.save("Save the file")?;
    test.wait("done")?;
    let same = std::fs::read(test.place.folder.join("film.mp4"))? == shelf.files["/film.mp4"];
    checks.push(("a direct file is saved", same.to_string(), "true"));
    test.quit()?;
    Ok(checks)
}

/// What dash must leave alone, and what goes wrong.
fn refusals(shelf: &Arc<Shelf>, bits: &[Bit]) -> Result<Checks> {
    let mut checks = Checks::new();
    let mut test = Test::new(shelf.serve()?)?;
    for (name, page, says) in [
        (
            "an encrypted stream",
            "mse/at/ts/locked.m3u8",
            "film offers Protected",
        ),
        (
            "a stream with copy protection",
            "mse/at/ts/drm.m3u8",
            "film offers Protected",
        ),
        (
            "a protected manifest",
            "mse/at/locked.mpd",
            "film offers Protected",
        ),
        (
            "a live broadcast",
            "mse/at/ts/live.m3u8",
            "film offers Live",
        ),
        (
            "a list that is gone",
            "mse/at/ts/none.m3u8",
            "film offers Web(Refused(404))",
        ),
    ] {
        checks.push((name, test.offers(page)?, says));
    }
    checks.push((
        "nothing was asked for with a key",
        shelf.count("/key").to_string(),
        "0",
    ));

    test.offers("mse/at/ts/gone.m3u8")?;
    test.save("Save the video")?;
    checks.push((
        "pieces that are gone",
        test.wait("failed")?.contains("failed").to_string(),
        "true",
    ));
    test.offers("mse/at/ts/noise.m3u8")?;
    test.save("Save the video")?;
    checks.push((
        "pieces that are noise",
        test.wait("failed")?.contains("failed").to_string(),
        "true",
    ));
    let films = files(&test.place.folder)?;
    let films = films
        .iter()
        .filter(|it| it.extension().is_some_and(|it| it == "mp4"));
    checks.push(("neither looks like a film", films.count().to_string(), "0"));
    for file in 1..=test.file {
        test.dash.tell(&format!("download remove {file}"))?;
    }
    test.log.quiet(&test.dash, 500);
    checks.push(("removed, nothing is left", names(&test.place.folder)?, ""));

    test.offers("mse/at/ts/shaky.m3u8")?;
    // The numbers begin again with an empty list.
    test.file = 0;
    test.save("Save the video")?;
    test.wait("done")?;
    let same = compare(&test.newest()?, bits)?;
    checks.push(("connections that break and wait", same, "same"));
    test.quit()?;
    Ok(checks)
}

/// Pausing, cancelling, and a dash that ends in the middle.
fn breaks(shelf: &Arc<Shelf>, bits: &[Bit]) -> Result<Checks> {
    let mut checks = Checks::new();
    let port = shelf.serve()?;
    let mut test = Test::new(port)?;
    test.offers("mse/at/ts/slow.m3u8")?;
    test.save("Save the video")?;
    test.log.quiet(&test.dash, 1500);
    test.dash.tell("download pause 1")?;
    test.wait("paused")?;
    test.log.quiet(&test.dash, 1000);
    let before = shelf.count("/slow/ts/");
    test.log.quiet(&test.dash, 1500);
    let after = shelf.count("/slow/ts/");
    checks.push((
        "asks for nothing while paused",
        (after - before).to_string(),
        "0",
    ));
    test.dash.tell("download resume 1")?;
    test.wait("done")?;
    checks.push((
        "paused and resumed",
        compare(&test.newest()?, bits)?,
        "same",
    ));

    test.offers("mse/at/ts/slow.m3u8")?;
    test.save("Save the video")?;
    test.log.quiet(&test.dash, 1200);
    test.dash.tell("download cancel 2")?;
    test.wait("cancelled")?;
    test.log.quiet(&test.dash, 1500);
    checks.push((
        "cancelled, nothing is left",
        names(&test.place.folder)?,
        "ts slow m3u8 plays.mp4",
    ));
    test.dash.tell("download retry 2")?;
    test.wait("done")?;
    checks.push((
        "cancelled and saved again",
        compare(&test.place.folder.join("ts slow m3u8 plays (1).mp4"), bits)?,
        "same",
    ));

    // Stopped by force, through the handle of the dash that this test started.
    let mut place = test.quit()?;
    let cuts = std::env::var("DASH_CUTS")
        .ok()
        .and_then(|it| it.parse().ok());
    let cuts: u64 = cuts.unwrap_or(4);
    let pieces = (SECONDS / PIECE) as usize;
    let (mut same, mut again) = (0, 0);
    for cut in 0..cuts {
        let (dash, mut log) = place.start(crate::site::serve()?, &[])?;
        log.wait(&dash, "settled")?;
        let mut test = Test {
            place,
            dash,
            log,
            port,
            tab: 1,
            file: 2 + cut as usize,
        };
        test.offers("mse/at/ts/slow.m3u8")?;
        let before = shelf.count("/slow/ts/");
        test.save("Save the video")?;
        // Anywhere between the first piece and the last.
        let moment = 300 + 5_500 * ((cut * 7) % cuts) / cuts;
        test.log.quiet(&test.dash, moment);
        test.dash.running.child.kill()?;
        let Test {
            dash, place: kept, ..
        } = test;
        end_and_keep(dash, &kept.profile.0)?;
        place = kept;
        let asked = shelf.count("/slow/ts/");
        let (mut dash, mut log) = place.start(crate::site::serve()?, &[])?;
        log.wait(&dash, "settled")?;
        let file = 3 + cut;
        // It goes on by itself.
        log.wait_long(&dash, &format!("file {file} done"), 60)?;
        let twice = (shelf.count("/slow/ts/") - before).saturating_sub(pieces);
        println!(
            "stopped after {moment} ms and {} pieces: {twice} fetched twice",
            asked - before
        );
        let film = format!("ts slow m3u8 plays ({}).mp4", 2 + cut);
        same += usize::from(compare(&place.folder.join(film), bits)? == "same");
        // Six at once for the time between two notes, and the look at the size.
        again += usize::from(twice > 26);
        dash.tell("quit")?;
        dash.ended_within(Duration::from_secs(10))?;
        end_and_keep(dash, &place.profile.0)?;
    }
    let all = format!("{same} of {cuts} the same, {again} from the beginning");
    let right = all == format!("{cuts} of {cuts} the same, 0 from the beginning");
    println!("stopped by force: {all}");
    checks.push(("films go on after a crash", right.to_string(), "true"));
    let left = files(&place.folder)?;
    let left = left
        .iter()
        .filter(|it| it.extension().is_none_or(|it| it != "mp4"));
    checks.push((
        "nothing is left after the crashes",
        left.count().to_string(),
        "0",
    ));
    Ok(checks)
}

/// Streams that their makers publish for trying players, each once and in a small quality.
const PUBLIC: &[(&str, &str, &str, &str)] = &[
    (
        "HLS with TS",
        "634.567",
        "288p",
        "https://test-streams.mux.dev/x36xhzz/x36xhzz.m3u8",
    ),
    (
        "HLS with TS and ranges",
        "1800",
        "234p",
        "https://devstreaming-cdn.apple.com/videos/streaming/examples/bipbop_16x9/bipbop_16x9_variant.m3u8",
    ),
    (
        "DASH",
        "193.68",
        "180p",
        "https://dash.akamaized.net/envivio/EnvivioDash3/manifest.mpd",
    ),
    (
        "DASH with many qualities",
        "634.566",
        "180p",
        "https://dash.akamaized.net/akamai/bbb_30fps/bbb_30fps.mpd",
    ),
    (
        "HLS with MP4 and sound apart",
        "600",
        "270p",
        "https://devstreaming-cdn.apple.com/videos/streaming/examples/img_bipbop_adv_example_fmp4/master.m3u8",
    ),
];

fn public(shelf: &Arc<Shelf>, _: &[Bit]) -> Result<Checks> {
    let mut test = Test::new(shelf.serve()?)?;
    for (name, seconds, quality, list) in PUBLIC {
        let page = format!("mse/at/{}?{seconds},{list}", name.replace(' ', "-"));
        let found = test.offers(&page)?;
        println!("{name}: {found}");
        if found.contains("Err") || !found.contains(quality.trim_end_matches('p')) {
            continue;
        }
        let begin = Instant::now();
        test.save(quality)?;
        let line = format!("file {} ", test.file);
        while !["done", "failed"].iter().any(|it| {
            let end = format!("{line}{it}");
            test.log.0.iter().any(|line| line.starts_with(&end))
        }) {
            ensure!(begin.elapsed() < Duration::from_secs(300), "too slow");
            test.log.quiet(&test.dash, 500);
        }
        println!(
            "   after {:.0} s: {:?}",
            begin.elapsed().as_secs_f64(),
            test.log.0.last()
        );
        let Ok(path) = test.newest() else { continue };
        let bits = film::bits(&path)?;
        for is_picture in [true, false] {
            let one: Vec<_> = bits
                .iter()
                .filter(|it| it.is_picture == is_picture)
                .collect();
            let ends = one.iter().map(|it| it.time).max().unwrap_or(0) as f64 / 1e7;
            let begins = one.iter().map(|it| it.time).min().unwrap_or(0) as f64 / 1e7;
            println!(
                "   picture {is_picture}: {} frames, {begins:.3} to {ends:.3} s",
                one.len()
            );
        }
        let to = std::env::temp_dir().join(format!("{}.mp4", name.replace(' ', "-")));
        std::fs::rename(&path, &to)?;
    }
    test.quit()?;
    Ok(Checks::new())
}

/// Films saved from both kinds of windows. Only one may leave something in the profile.
fn private(shelf: &Arc<Shelf>, bits: &[Bit]) -> Result<Checks> {
    let mut checks = Checks::new();
    let mut test = Test::new(shelf.serve()?)?;
    let unique = std::process::id();
    let (normal, private) = (format!("normark{unique}"), format!("primark{unique}"));
    let mut scan = Scan::default();
    test.offers(&format!("mse/at/ts/slow.m3u8?{normal}"))?;
    test.save("Save the video")?;
    test.log.quiet(&test.dash, 2500);
    let profile = test.place.profile.0.join("data");
    scan.look(&profile, &normal, &private)?;
    test.wait("done")?;
    test.dash.tell("private-window")?;
    test.log.wait(&test.dash, "private window")?;
    let page = format!(
        "http://127.0.0.1:{}/mse/at/ts/slow.m3u8?{private}",
        test.port
    );
    test.dash.tell(&format!("private open {page}"))?;
    test.log.wait(&test.dash, "film there")?;
    test.dash.tell("private film")?;
    test.log.wait(&test.dash, "film offers")?;
    test.log.0.clear();
    test.dash.tell("private choose Save the video")?;
    let end = Instant::now() + Duration::from_secs(40);
    while !test.log.0.iter().any(|line| line.contains(" done ")) {
        ensure!(Instant::now() < end, "not saved: {:#?}", test.log.0);
        test.log.quiet(&test.dash, 200);
        scan.look(&profile, &normal, &private)?;
    }
    let film = test.place.folder.join("ts slow m3u8 plays (1).mp4");
    checks.push((
        "a film from a private window",
        compare(&film, bits)?,
        "same",
    ));
    test.dash.tell("quit")?;
    test.dash.ended_within(Duration::from_secs(15))?;
    scan.look(&profile, &normal, &private)?;
    let list = |files: &std::collections::BTreeSet<String>| {
        files.iter().cloned().collect::<Vec<_>>().join(", ")
    };
    checks.push(("what the profile knows of it", list(&scan.private), ""));
    let finds = scan.normal.contains("dash.db").to_string();
    checks.push(("the other film is found", finds, "true"));
    let notes = std::fs::read_dir(profile.join("downloads")).map_or(0, Iterator::count);
    checks.push(("notes that are left", notes.to_string(), "0"));
    Ok(checks)
}

/// A page that plays a film which can be saved, for as long as the test runs.
pub fn page_to_save() -> Result<String> {
    let folder = crate::Profile::new()?;
    let (shelf, _) = Shelf::new(&folder.0)?;
    let port = Arc::new(shelf).serve()?;
    Ok(format!("http://127.0.0.1:{port}/mse/at/ts/master.m3u8"))
}

pub fn run() -> Result<()> {
    let folder = crate::Profile::new()?;
    let (shelf, bits) = Shelf::new(&folder.0)?;
    let shelf = Arc::new(shelf);
    println!("the film: {} frames, {SECONDS} s", bits.len());
    if std::env::var("DASH_FILMS").is_ok_and(|it| it == "serve") {
        // For looking at it by hand.
        println!("http://127.0.0.1:{}/mse/at/two/master.m3u8", shelf.serve()?);
        thread::sleep(Duration::from_secs(3600));
    }
    let mut checks = Checks::new();
    let only = std::env::var("DASH_FILMS").unwrap_or_default();
    for (name, test) in [
        ("kinds", kinds as fn(&Arc<Shelf>, &[Bit]) -> Result<Checks>),
        ("refusals", refusals),
        ("breaks", breaks),
        ("private", private),
        ("public", public),
    ] {
        // Those of others only when asked for.
        if only == name || only.is_empty() && name != "public" {
            checks.extend(test(&shelf, &bits)?);
        }
    }
    print(checks)
}
