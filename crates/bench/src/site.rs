//! Local test pages, so that results do not depend on the internet.
//!
//! `127.0.0.1` and `localhost` are different sites to a browser, which gives two
//! tabs separate renderer processes, like two real websites.

use std::{
    io::{BufRead, BufReader, Write},
    net::{TcpListener, TcpStream},
    sync::atomic::{AtomicBool, Ordering},
    thread,
};

use anyhow::Result;

/// Number of small files the `requests` page loads.
pub const REQUEST_COUNT: usize = 400;

/// Whether the front page has a fault, once "/broken" was opened.
static BUSY: AtomicBool = AtomicBool::new(false);

/// Starts the server and returns its port. It stops with the process.
pub fn serve() -> Result<u16> {
    let listener = TcpListener::bind(("127.0.0.1", 0))?;
    let port = listener.local_addr()?.port();
    // `localhost` may resolve to IPv6 first, so answer there too.
    let second = TcpListener::bind(("::1", port));
    for listener in std::iter::once(listener).chain(second) {
        thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                thread::spawn(move || {
                    // A browser closing its connection is normal.
                    let _ = answer(stream);
                });
            }
        });
    }
    Ok(port)
}

fn answer(stream: TcpStream) -> Result<()> {
    stream.set_nodelay(true)?;
    let mut writer = stream.try_clone()?;
    let mut lines = BufReader::new(stream).lines();
    while let Some(request) = lines.next() {
        let request = request?;
        // Of the headers, only the start of a resumed download matters.
        let mut start = 0;
        for line in lines.by_ref() {
            let line = line?.to_ascii_lowercase();
            if line.is_empty() {
                break;
            }
            if let Some(range) = line.strip_prefix("range: bytes=") {
                let from = range.split('-').next().unwrap_or("");
                start = from.parse().unwrap_or(0);
            }
        }
        let path = request.split(' ').nth(1).unwrap_or("/");
        if path == "/slow" {
            return slow_download(writer);
        }
        if let Some(name) = path.strip_prefix("/file/") {
            STARTS
                .lock()
                .unwrap_or_else(|lock| lock.into_inner())
                .push((name.to_owned(), start));
            return send_file(writer, name, start);
        }
        if path == "/blocker.zip" {
            let zip = std::env::var("DASH_TEST_BLOCKER").unwrap_or_default();
            let zip = std::fs::read(zip)?;
            write!(
                writer,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n",
                zip.len()
            )?;
            writer.write_all(&zip)?;
            continue;
        }
        if path == "/moved" {
            write!(
                writer,
                "HTTP/1.1 302 Found\r\nLocation: /article\r\nContent-Length: 0\r\n\r\n"
            )?;
            continue;
        }
        if path == "/clip.webm" {
            const CLIP: &[u8] = include_bytes!("clip.webm");
            write!(
                writer,
                "HTTP/1.1 200 OK\r\nContent-Type: video/webm\r\nContent-Length: {}\r\n\r\n",
                CLIP.len()
            )?;
            writer.write_all(CLIP)?;
            continue;
        }
        if path == "/broken" {
            BUSY.store(true, Ordering::Relaxed);
        }
        if path == "/broken" || (path == "/" && BUSY.load(Ordering::Relaxed)) {
            writer.write_all(b"HTTP/1.1 503 Busy\r\nContent-Length: 0\r\n\r\n")?;
            continue;
        }
        if let Some(answer) = failure(path) {
            writer.write_all(answer)?;
            if path == "/nonsense" {
                return Ok(());
            }
            continue;
        }
        let (kind, body) = page(path);
        write!(
            writer,
            "HTTP/1.1 200 OK\r\nContent-Type: {kind}\r\nContent-Length: {}\r\n\
             Cache-Control: no-store\r\n\r\n{body}",
            body.len()
        )?;
        writer.flush()?;
    }
    Ok(())
}

/// Servers that have a problem, with and without a page that says so.
fn failure(path: &str) -> Option<&'static [u8]> {
    Some(match path {
        "/empty-500" => b"HTTP/1.1 500 Oops\r\nContent-Length: 0\r\n\r\n",
        "/empty-404" => b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n",
        "/own-404" => {
            b"HTTP/1.1 404 Not Found\r\nContent-Type: text/html\r\nContent-Length: 28\r\n\r\n\
              <title>Lost</title>Not here."
        }
        "/circles" => b"HTTP/1.1 302 Found\r\nLocation: /circles\r\nContent-Length: 0\r\n\r\n",
        "/nonsense" => b"\x01\x02 this is no answer of a web server\r\n\r\n",
        _ => return None,
    })
}

/// From which byte on each file was asked for.
pub static STARTS: std::sync::Mutex<Vec<(String, usize)>> = std::sync::Mutex::new(Vec::new());

pub const DOWNLOAD_SECONDS: usize = 34;
pub const DOWNLOAD_SIZE: usize = DOWNLOAD_SECONDS * 10 * 1000;

/// A file that takes a while, so that a tab could fall asleep meanwhile.
fn slow_download(mut writer: TcpStream) -> Result<()> {
    write!(
        writer,
        "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\n\
         Content-Disposition: attachment; filename=slow.bin\r\n\
         Content-Length: {DOWNLOAD_SIZE}\r\nConnection: close\r\n\r\n"
    )?;
    for _ in 0..DOWNLOAD_SECONDS * 10 {
        writer.write_all(&[7; 1000])?;
        thread::sleep(std::time::Duration::from_millis(100));
    }
    Ok(())
}

/// The content of a test file. Every file and every part of it is different, so
/// that a mistake in joining parts shows.
pub fn file(name: &str) -> Vec<u8> {
    let mut state = name.bytes().fold(7_u32, |state, byte| {
        state.wrapping_mul(31).wrapping_add(byte.into())
    });
    let mut next = || {
        state = state.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        (state >> 16) as u8
    };
    (0..3_000_000).map(|_| next()).collect()
}

/// Sends about one megabyte each second, from any place on.
fn send_file(mut writer: TcpStream, name: &str, start: usize) -> Result<()> {
    let content = file(name);
    let size = content.len();
    let rest = content.get(start..).unwrap_or_default();
    let status = match start {
        0 => "200 OK".into(),
        _ => format!(
            "206 Partial Content\r\nContent-Range: bytes {start}-{}/{size}",
            size - 1
        ),
    };
    // A program keeps its name: the engine asks about it.
    let kind = if name.ends_with(".held.exe") {
        ""
    } else {
        ".bin"
    };
    write!(
        writer,
        "HTTP/1.1 {status}\r\nContent-Type: application/octet-stream\r\n\
         Content-Disposition: attachment; filename={name}{kind}\r\nETag: \"{name}\"\r\n\
         Accept-Ranges: bytes\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        rest.len()
    )?;
    for part in rest.chunks(20_000) {
        writer.write_all(part)?;
        thread::sleep(std::time::Duration::from_millis(20));
    }
    // Like a real server: only when the browser has read everything and hung up. Closing at
    // once can throw away what it has not read yet, above all after a pause.
    writer.shutdown(std::net::Shutdown::Write)?;
    writer.set_read_timeout(Some(std::time::Duration::from_secs(30)))?;
    let _ = std::io::copy(&mut writer, &mut std::io::sink());
    Ok(())
}

fn page(path: &str) -> (&'static str, String) {
    match path.split('?').next().unwrap_or(path) {
        "/article" => ("text/html", ARTICLE.into()),
        // Pages on the way to another one.
        "/check" => (
            "text/html",
            "<title>Just a moment...</title><script>setTimeout(() => \
             location.replace('/article?behind-the-check'), 700)</script>"
                .into(),
        ),
        "/hop" => (
            "text/html",
            "<title>On the way</title><script>onload = () => setTimeout(() => \
             location.href = '/article?behind-the-hop', 700)</script>"
                .into(),
        ),
        "/soon" => (
            "text/html",
            "<title>Your file comes soon</title><script>onload = () => setTimeout(() => \
             location.href = '/file/soon.bin', 700)</script>"
                .into(),
        ),
        "/story" => ("text/html", STORY.into()),
        "/words" => ("text/html", WORDS.into()),
        "/steps" => ("text/html", STEPS.into()),
        "/find-from" => ("text/html", FIND_FROM.into()),
        "/warns-later" => ("text/html", WARNS_LATER.into()),
        "/story-plain" => ("text/html", STORY.replace("onload = () => getSelection().selectAllChildren(part);", "")),
        "/story-ears" => ("text/html", STORY.replace("onload = () => getSelection().selectAllChildren(part);", "onload = () => getSelection().selectAllChildren(part); for (const n of ['mousedown','mouseup','auxclick','blur','focus']) addEventListener(n, e => document.title += ' ' + n);")),
        "/counter" => ("text/html", COUNTER.into()),
        "/opener" => ("text/html", OPENER.into()),
        "/hang" => ("text/html", HANG.into()),
        "/framed" => (
            "text/html",
            "<!doctype html><title>framed</title><iframe src=/guarded></iframe>\
             <script>onload = () => { frames[0].focus(); frames[0].field.focus(); }</script>"
                .into(),
        ),
        _ if let Some(name) = path.strip_prefix("/get/") => (
            "text/html",
            format!(
                "<!doctype html><title>get</title><script>
                 onload = () => location.href = '/file/{name}';</script>"
            ),
        ),
        _ if let Some(page) = path.strip_prefix("/edit/") => {
            ("text/html", crate::typing::page(page))
        }
        "/video" => ("text/html", VIDEO.into()),
        _ if let Some(kind) = path.strip_prefix("/unwatched/") => {
            ("text/html", UNWATCHED.replace("KIND", kind))
        }
        "/foreign-video" => ("text/html", FOREIGN_VIDEO.into()),
        "/typed" => ("text/html", TYPED.into()),
        "/login" => ("text/html", LOGIN.into()),
        "/sign-in" => ("text/html", SIGN_IN.into()),
        "/inside" => (
            "text/html",
            "<!doctype html><title>inside</title>Welcome".into(),
        ),
        "/drawn" => ("text/html", DRAWN.into()),
        "/look" => ("text/html", LOOK.into()),
        "/memory" => ("text/html", MEMORY.into()),
        "/links" => ("text/html", LINKS.into()),
        "/get" => ("text/html", GET.into()),
        "/bridge" => ("text/html", BRIDGE.into()),
        "/windows" => ("text/html", WINDOWS.into()),
        "/good-window" => ("text/html", GOOD_WINDOW.into()),
        "/flood" => ("text/html", FLOOD.into()),
        "/escape" => ("text/html", ESCAPE.into()),
        "/guarded" => ("text/html", GUARDED.into()),
        "/audio" => ("text/html", AUDIO.into()),
        "/basics" => ("text/html", BASICS.into()),
        "/programs" => ("text/html", PROGRAMS.into()),
        "/saving" => ("text/html", SAVING.into()),
        "/dot.svg" => ("image/svg+xml", DOT.into()),
        "/hum" => ("text/html", HUM.into()),
        "/call" => ("text/html", CALL.into()),
        "/camera" => ("text/html", CAMERA.into()),
        "/video-call" => ("text/html", VIDEO_CALL.into()),
        "/framed-camera" => ("text/html", FRAMED.into()),
        "/ask" => ("text/html", ASK.into()),
        "/ads" => ("text/html", ADS.into()),
        "/marks" => ("text/html", MARKS.into()),
        "/download" => ("text/html", DOWNLOAD.into()),
        "/scroll" => ("text/html", SCROLL.into()),
        "/untouched" => ("text/html", UNTOUCHED.into()),
        "/keys" => ("text/html", KEYS.into()),
        "/wake" => ("text/html", WAKE.into()),
        "/requests" => (
            "text/html",
            REQUESTS.replace("COUNT", &REQUEST_COUNT.to_string()),
        ),
        _ => ("text/plain", "ok".into()),
    }
}

/// For saving as Markdown: an article with what belongs in it and what does not.
const STORY: &str = r#"<!doctype html><title>A story</title>
<nav><a href=/a>Navigation</a> <a href=/b>More</a></nav>
<main><h1>A story</h1><p>It has <a href="/other?a=1">a link</a> and
<a href="javascript:alert(1)">a trap</a>, and it is long enough to be the main part of this page,
because a page is more than its menus. It goes on for a while, so that there is no doubt.</p>
<table><tr><th>Name</th><th>Count</th></tr><tr><td>a | b</td><td>2</td></tr></table>
<ul><li>one</li><li>two</li></ul><p>&lt;img src=x onerror=alert(1)&gt;</p>
<p id=part>Only <b>this</b> part.</p>
<p style="display:none">SECRET-HIDDEN</p><textarea>SECRET-TYPED</textarea>
<script>const it = 'SECRET-SCRIPT';</script></main>
<script>onload = () => getSelection().selectAllChildren(part);</script>"#;

/// Steps to give to the companion.
const STEPS: &str = r#"<!doctype html><meta charset=utf-8><title>Steps</title>
<style>button{height:30px;margin:0 6px 4px 0;user-select:none} #wide{word-break:break-all}</style>
<ol id=four><li>Open the case.<li>Take &lt;b&gt;it&lt;/b&gt; out &amp; look.<li>नमस्ते 👨‍👩‍👧<li>Close the case.</ol>
<ol id=pictured><li>Look at it.<br><img width=40 height=24 alt="inside picture" src="data:image/svg+xml,<svg xmlns='http://www.w3.org/2000/svg'/>"><li>Turn it.</ol>
<img width=40 height=24 alt="outside picture" src="data:image/svg+xml,<svg xmlns='http://www.w3.org/2000/svg'/>">
<div id=warned><ol><li>Unplug it.<table><tr><td><div>WARNING</div></td><td><div>It may be hot. Wait an hour.</div></td></tr></table><li>Open it.<p>Note: Keep the screws.</p><li>Close it.</ol></div>
<p id=one>Only this</p><p id=wide>long</p><div id=many style="height:120px;overflow:hidden"></div>
<input id=field value="typed here" aria-label="typed here">
<input id=secret type=password value="hunter two" aria-label=secret>
<div id=editor contenteditable>written here</div>
<script>
wide.textContent = 'é'.repeat(501);
for (let n = 0; n < 31; n++) many.append(Object.assign(document.createElement('div'), { textContent: 'line ' + n }));
const all = it => () => { document.activeElement.blur(); getSelection().selectAllChildren(it); };
const jobs = {
  Four: all(four), One: all(one), 'With picture': all(pictured), 'With warnings': all(warned), 'Too long': all(wide), 'Too many': all(many),
  'A field': () => { field.focus(); field.select(); },
  'A password': () => { secret.focus(); secret.select(); },
  'An editor': () => { editor.focus(); getSelection().selectAllChildren(editor); },
};
for (const [name, job] of Object.entries(jobs)) {
  const button = document.createElement('button');
  button.textContent = name;
  button.onmousedown = event => event.preventDefault();
  button.onclick = job;
  document.body.prepend(button);
}
</script>"#;

/// Brings a program after a moment, so that the user can be somewhere else by then.
const WARNS_LATER: &str = r#"<!doctype html><title>Later</title>
<script>setTimeout(() => { location = '/get/warns.held.exe'; }, 2500)</script>"#;

/// The same words five times, and each can be selected as a user or a page does it.
const FIND_FROM: &str = r#"<!doctype html><title>Find from</title>
<style>button{height:30px;user-select:none}p,h2{margin:9px}</style>
<h2 id=one>green gate</h2><p id=two>a green gate here</p><p id=three>the <b>green</b> gate there</p>
<h2 id=four>green gate</h2><p id=five>last green gate</p>
<script>
const all = [one, two, three, four, five];
const pick = (from, start, to, end) => getSelection().setBaseAndExtent(from, start, to, end);
const jobs = {};
for (const [at, it] of all.entries()) {
  const first = it.firstChild, last = it.lastChild;
  const start = first.data.indexOf('green');
  const inside = start < 0 ? [it.children[0].firstChild, 0] : [first, start];
  const end = [last, start < 0 ? 5 : start + 10];
  jobs['exact ' + (at + 1)] = () => pick(...inside, ...end);
  if (last.data.length > end[1]) jobs['space ' + (at + 1)] = () => pick(...inside, last, end[1] + 1);
  if (start > 0) jobs['before ' + (at + 1)] = () => pick(first, start - 1, ...end);
  if (start === 0) jobs['block ' + (at + 1)] = () => pick(...inside, all[at + 1], 0);
}
for (const [name, job] of Object.entries(jobs)) {
  const button = document.createElement('button');
  button.textContent = name;
  button.onmousedown = event => event.preventDefault();
  button.onclick = job;
  document.body.append(button);
}
</script>"#;

/// Things that can be selected.
const WORDS: &str = r#"<!doctype html><title>Words</title>
<style>button{display:block;height:34px;user-select:none}</style>
<p id=few>blue door</p><p id=two>first line<br>second line</p><p id=long></p><p>a blue door again</p>
<input id=secret type=password value="hunter two"><input id=field value="typed here">
<div id=editor contenteditable>written here</div>
<script>
long.textContent = 'many words '.repeat(30);
const jobs = {
  Nothing: () => { document.activeElement.blur(); getSelection().removeAllRanges(); },
  'Two lines': () => { document.activeElement.blur(); getSelection().selectAllChildren(two); },
  Password: () => { secret.focus(); secret.select(); },
  Field: () => { field.focus(); field.select(); },
  Editor: () => { editor.focus(); getSelection().selectAllChildren(editor); },
  Long: () => { document.activeElement.blur(); getSelection().selectAllChildren(long); },
  'A few': () => { document.activeElement.blur(); getSelection().selectAllChildren(few); },
};
for (const [name, job] of Object.entries(jobs)) {
  const button = document.createElement('button');
  button.textContent = name;
  button.onmousedown = event => event.preventDefault();
  button.onclick = job;
  document.body.append(button);
}
</script>"#;

/// Like a busy news page: thousands of elements and 40 MB of script data.
const ARTICLE: &str = r#"<!doctype html><title>Article</title><body><script>
for (let i = 0; i < 4000; i++) {
  const p = document.createElement('p');
  p.textContent = 'Paragraph ' + i + ' ' + 'lorem ipsum dolor sit amet '.repeat(8);
  document.body.append(p);
}
window.data = Array.from({length: 40}, (_, i) => new Uint8Array(1 << 20).fill(i + 1));
</script>"#;

/// Plays a clip, and later tries what only a click by the user allows. The clip was
/// recorded from a canvas for this test.
const VIDEO: &str = r#"<!doctype html><title>video</title><body style="margin:0;background:#111">
<video id=clip loop muted autoplay controls style="width:100%"></video><script>
fetch('/clip.webm').then(it => it.blob()).then(it => { clip.src = URL.createObjectURL(it); });
setTimeout(() => {
  const clicked = navigator.userActivation.hasBeenActive;
  if (location.search) {
    setInterval(() => {
      document.title = `frames ${clip.getVideoPlaybackQuality().totalVideoFrames}`;
    }, 1000);
    return;
  }
  document.title = `clicked ${clicked} opens ${window.open('/plain') !== null} sees ${typeof dashVideo}`;
}, location.search ? 0 : 27000);
</script>"#;

/// Videos that play while the user does something else, as on the pages of large sites.
const UNWATCHED: &str = r#"<!doctype html><title>unwatched</title>
<body style="margin:0;background:#111"><div id=place></div><script>
const video = (size, more = '') =>
  `<video loop muted autoplay controls ${more} style="${size};object-fit:cover"></video>`;
place.innerHTML = {
  shorts: `<div style="display:flex">${'<a href=/plain>' + video('width:300px;height:530px') + '</a>'}</div>`,
  link: `<a href=/plain>${video('width:100vw;height:90vh')}</a>`,
  named: `<div class="inline-preview-ui">${video('width:100vw;height:90vh')}</div>`,
  ad: `<div class="html5-video-player ad-showing">${video('width:100vw;height:90vh')}</div>`,
  tiny: video('width:320px;height:180px'),
  decoration: video('width:100vw;height:90vh').replace('controls', ''),
  brief: video('width:100vw;height:90vh', 'id=brief'),
}['KIND'];
const clip = document.querySelector('video');
fetch('/clip.webm').then(it => it.blob()).then(it => {
  clip.src = URL.createObjectURL(it);
  if (clip.id === 'brief') setInterval(() => clip.paused ? clip.play() : clip.pause(), 1200);
});
</script>"#;

/// The clip as if from another site, which keeps its pixels from this page.
const FOREIGN_VIDEO: &str = r#"<!doctype html><title>foreign</title><body style="margin:0">
<video id=clip loop muted autoplay controls style="width:100%"></video><script>
clip.src = `http://localhost:${location.port}/clip.webm`;
</script>"#;

/// Stops answering once something is typed.
const HANG: &str = r#"<!doctype html><title>hang</title><input id=field autofocus><script>
field.oninput = () => { document.title = 'hanging'; setTimeout(() => { for (;;); }, 200); };
</script>"#;

/// Opens a tab that can reach back to this page, once something is typed.
const OPENER: &str = r#"<!doctype html><title>opener</title><input id=field autofocus><script>
field.oninput = () => window.open('/plain');
</script>"#;

/// Reports its text whenever it is shown.
const TYPED: &str = r#"<!doctype html><title>typed</title><input id=field autofocus><script>
document.addEventListener('visibilitychange', () => {
  if (!document.hidden) document.title = 'text ' + field.value;
});
</script>"#;

/// Reports whether it was asked to look dark.
/// What draws the page, as the page sees it.
const DRAWN: &str = r#"<!doctype html><title>drawn</title><canvas id="c"></canvas><script>
const gl = c.getContext('webgl');
const about = gl && gl.getExtension('WEBGL_debug_renderer_info');
document.title = 'drawn by ' + (about ? gl.getParameter(about.UNMASKED_RENDERER_WEBGL) : 'none');
</script>"#;

const LOOK: &str = r#"<!doctype html><title>look</title><script>
const dark = matchMedia('(prefers-color-scheme: dark)');
const tell = () => document.title = 'look ' + (dark.matches ? 'dark' : 'light');
dark.onchange = tell;
tell();
</script>"#;

/// Reports whether it was here before.
const MEMORY: &str = r#"<!doctype html><title>memory</title><script>
const known = [document.cookie.includes('seen'), 'seen' in localStorage];
document.title = 'known ' + known.join(' ');
document.cookie = 'seen=1; max-age=9999';
localStorage.seen = 1;
</script>"#;

/// A link that fills the page, an ordinary one and one for a new window.
const LINKS: &str = r#"<!doctype html><title>links</title><style>
a { display: block; height: 100px; background: silver; margin: 0 }
body { margin: 0 }
</style><a href=/plain?1>here</a><a href=/plain?2 target=_blank>window</a><a href=/file/a.bin>file</a>"#;

/// Downloads a small file once something is typed.
const GET: &str = r#"<!doctype html><title>get</title><input id=field autofocus>
<a id=link href="data:application/octet-stream,12345" download=small.bin></a><script>
field.oninput = () => link.click();
</script>"#;

/// Looks for a way into dash. The engine's function for messages is always there, but
/// dash has turned messages off and does not listen for any.
const BRIDGE: &str = r#"<!doctype html><title>bridge</title><script>
const found = [];
try { if (Object.keys(chrome.webview.hostObjects.sync).length) found.push('objects'); } catch {}
if (typeof dashVideo !== 'undefined' || typeof dashGlow !== 'undefined') found.push('glow');
if (Object.getOwnPropertyNames(window).some(name => /^dash/i.test(name))) found.push('names');
document.title = 'bridge ' + (found.join(' ') || 'none');
</script>"#;

/// Opens what only dash itself could open. No click is behind it.
const WINDOWS: &str = r#"<!doctype html><title>windows</title><script>
for (const url of ['file:///C:/Windows/win.ini', 'edge://settings', 'data:text/html,x'])
  try { window.open(url); } catch {}
</script>"#;

const GOOD_WINDOW: &str = r#"<!doctype html><title>good</title><script>open('/plain');</script>"#;

/// Does everything at once that dash has to look at.
const FLOOD: &str = r#"<!doctype html><title>flood</title><script>
let count = 0;
setInterval(() => {
  for (let i = 0; i < 20; i++) {
    document.title = 'flood ' + count++ + 'x'.repeat(5000);
    try { history.pushState(0, '', '/flood?' + count + 'y'.repeat(1500)); } catch {}
  }
  if (count < 5000) Notification.requestPermission();
  if (count < 5000) open('/plain?' + count);
}, 1);
</script>"#;

/// The name leads out of the folder and hides its kind by writing backwards.
const ESCAPE: &str = r#"<!doctype html><title>escape</title><input id=field autofocus>
<a id=link href="data:application/octet-stream,12345"></a><script>
link.download = '..\\..\\up\u202Egpj.exe'.replace('.exe', '.txt');
field.onkeydown = () => link.click();
</script>"#;

/// Asks before it is left, once something was typed.
const GUARDED: &str = r#"<!doctype html><title>guarded</title><input id=field autofocus><script>
addEventListener('beforeunload', event => { if (field.value) event.preventDefault(); });
</script>"#;

/// Starts when something is typed, because pages may not start sound by
/// themselves. A very quiet, high tone.
const AUDIO: &str = r#"<!doctype html><title>audio</title><input id=field autofocus><script>
field.oninput = async () => {
  const sound = new AudioContext(), tone = sound.createOscillator(), volume = sound.createGain();
  tone.frequency.value = 17000;
  volume.gain.value = 0.004;
  tone.connect(volume).connect(sound.destination);
  await sound.resume();
  tone.start();
};
</script>"#;

/// Something of everything that people click on with the right button.
const BASICS: &str = r#"<!doctype html><title>basics</title>
<style>body { margin: 0; height: 4000px } body > * { position: absolute; margin: 0; left: 20px; font: 20px sans-serif }</style>
<a href="/story" style="top: 20px">a link to a story</a>
<img src="/dot.svg" alt="a dot" style="top: 60px; width: 80px; height: 80px">
<p style="top: 160px">Somewords</p>
<input id=field value="typed text" style="top: 210px; width: 200px">
<a href="/story" target="_blank" style="top: 260px">a link that opens a tab</a>
<iframe src="/article" style="top: 300px; width: 200px; height: 80px"></iframe>
<script>
addEventListener('scroll', () => document.title = 'basics at ' + Math.round(scrollY));
addEventListener('mouseup', event => { if (event.button > 2) document.title = 'side ' + event.button; });
addEventListener('drop', event => { event.preventDefault(); document.title = 'dropped'; });
</script>"#;

/// Links for other programs. Nobody has one for the last two.
const PROGRAMS: &str = r#"<!doctype html><title>programs</title>
<style>body { margin: 0 } a { position: absolute; left: 20px; font: 20px sans-serif }</style>
<a href="mailto:nobody@dash.example?subject=a%20test" style="top: 20px">a letter</a>
<a href="tel:+000" style="top: 60px">a call</a>
<a href="dash-test-nobody:x" style="top: 100px">something else</a>
<a href="mailto:nobody@dash.example" target="_blank" style="top: 140px">in a new tab</a>
<a href="javascript:setTimeout(() => location = 'dash-test-nobody:late', 6000)" style="top: 180px">later</a>
<a href="search-ms:query=x" style="top: 220px">a search in Windows</a>"#;

/// A link and a picture to save, and a program that is none.
const SAVING: &str = r#"<!doctype html><title>saving</title>
<style>body { margin: 0; background: #fff } body > * { position: absolute; left: 20px; font: 20px sans-serif }</style>
<a href="/file/notes.pdf" style="top: 20px">a file</a>
<img src="/dot.svg" alt="a dot" style="top: 60px; width: 80px; height: 80px">
<a href="/story" style="top: 160px">a page</a>
<a href="/file/setup.exe" style="top: 240px">a program</a>"#;

const DOT: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="80" height="80"><circle cx="40" cy="40" r="30" fill="#c33"/></svg>"##;

/// Plays after a key, and has nothing to write in.
const HUM: &str = r#"<!doctype html><title>hum</title><script>
onkeydown = async () => {
  const sound = new AudioContext(), tone = sound.createOscillator(), volume = sound.createGain();
  tone.frequency.value = 17000;
  volume.gain.value = 0.004;
  tone.connect(volume).connect(sound.destination);
  await sound.resume();
  tone.start();
  document.title = 'hum on';
  if (location.search) setTimeout(() => sound.close(), 1500);
};
</script>"#;

/// A call with itself: data only, no sound, camera or microphone.
const CALL: &str = r#"<!doctype html><title>call</title><script>
(async () => {
  const a = new RTCPeerConnection(), b = new RTCPeerConnection();
  // Candidates that arrive before the description would be lost.
  const gathered = side => new Promise(done => side.onicecandidate = event => event.candidate || done());
  const ready = [gathered(a), gathered(b)];
  a.onconnectionstatechange = () => document.title = 'call ' + a.connectionState;
  a.createDataChannel('data');
  await a.setLocalDescription(await a.createOffer());
  await ready[0];
  await b.setRemoteDescription(a.localDescription);
  await b.setLocalDescription(await b.createAnswer());
  await ready[1];
  await a.setRemoteDescription(b.localDescription);
})();
</script>"#;

/// A video call with itself, which also brings back a picture and a sound from "the other side".
/// "c" turns the camera off, "m" the microphone too, "l" goes on with a copy, "h" hangs up.
const VIDEO_CALL: &str = r#"<!doctype html><title>call</title><video id=other muted autoplay></video><script>
let stream;
const a = new RTCPeerConnection(), b = new RTCPeerConnection();
a.onicecandidate = event => b.addIceCandidate(event.candidate);
b.onicecandidate = event => a.addIceCandidate(event.candidate);
b.ontrack = event => { other.srcObject = event.streams[0]; document.title = 'call goes on'; };
(async () => {
  stream = await navigator.mediaDevices.getUserMedia({ video: true, audio: true });
  for (const track of stream.getTracks()) a.addTrack(track, stream);
  await a.setLocalDescription(await a.createOffer());
  await b.setRemoteDescription(a.localDescription);
  await b.setLocalDescription(await b.createAnswer());
  await a.setRemoteDescription(b.localDescription);
})();
const stop = kind => stream.getTracks().forEach(track => track.kind === kind && track.stop());
onkeydown = event => {
  if (event.key === 'c') stop('video');
  if (event.key === 'm') stop('audio');
  if (event.key === 'l') { const old = stream; stream = stream.clone(); old.getTracks().forEach(track => track.stop()); }
  if (event.key === 'h') { a.close(); b.close(); }
  document.title = 'pressed ' + event.key;
};
</script>"#;

/// The camera is used by a page inside this one.
const FRAMED: &str = r#"<!doctype html><title>framed</title><iframe id=inside allow="camera; microphone"></iframe><script>
inside.src = location.href.replace('127.0.0.1', 'localhost').replace('framed-camera', 'camera');
</script>"#;

const CAMERA: &str = r#"<!doctype html><title>camera</title><script>
navigator.mediaDevices.getUserMedia({ video: true, audio: true }).then(
  stream => { window.stream = stream; document.title = 'camera on'; },
  error => document.title = 'camera ' + error.name);
</script>"#;

/// Each key asks for what is named after the "?". Never shows what it got.
const ASK: &str = r#"<!doctype html><title>ask</title><input id=field autofocus><script>
const kind = location.search.slice(1);
const media = what => navigator.mediaDevices.getUserMedia(what).then(() => 'allowed');
const asks = {
  camera: () => media({ video: true }),
  microphone: () => media({ audio: true }),
  clipboard: () => navigator.clipboard.readText().then(() => 'allowed'),
  notifications: () => Notification.requestPermission(),
  location: () => new Promise(done => navigator.geolocation.getCurrentPosition(
    () => done('allowed'), error => done(error.code === 1 ? 'denied' : 'allowed'),
    { timeout: 3000 })),
};
let count = 0;
field.onkeydown = async () => {
  const number = ++count;
  const answer = await asks[kind]().catch(error => error.name);
  document.title = `${kind} ${number} ${answer}`;
};
</script>"#;

/// Counts what arrives from addresses that are on every list of ads and trackers.
const ADS: &str = r#"<!doctype html><title>page</title><script>
(async () => {
  const count = async list => {
    const loads = list.map(url => fetch(url).then(() => 1, () => 0));
    return (await Promise.all(loads)).reduce((sum, one) => sum + one);
  };
  const ads = await count(['/jsads-1.4.min.js', '/x_160x600_y']);
  document.title = `ads ${ads}, tracker ${await count(['/histats.js'])}`;
})();
</script>"#;

/// Leaves a mark everywhere a page can, after saying which marks it found.
const MARKS: &str = r#"<!doctype html><title>marks</title><input id=field autofocus><script>
(async () => {
  const mark = location.search.slice(1);
  const cache = await caches.open('marks');
  const found = [document.cookie, localStorage.mark, (await cache.keys()).length || ''];
  document.cookie = `mark=${mark}; max-age=9999`;
  localStorage.mark = mark;
  await cache.put('/kept?' + mark, new Response(mark));
  await new Promise(done => {
    const opened = indexedDB.open('marks', 1);
    opened.onupgradeneeded = () => opened.result.createObjectStore('marks').put(mark, 1);
    opened.onsuccess = opened.onerror = done;
  });
  document.title = `${mark} found ${found.filter(it => it).join(' ') || 'nothing'}`;
})();
addEventListener('beforeunload', event => { if (field.value) event.preventDefault(); });
</script>"#;

const DOWNLOAD: &str = r#"<!doctype html><title>download</title><script>
onload = () => location.href = '/slow';
</script>"#;

/// Reports where it is after loading. A page at its start scrolls to a place of
/// its own, and the first page opens the second one, once.
const SCROLL: &str = r#"<!doctype html><title>scroll</title><body style="height: 9000px"><script>
const second = location.search === '?second';
setTimeout(() => {
  document.title = (second ? 'second ' : 'first ') + scrollY;
  if (scrollY === 0) scrollTo(0, second ? 3000 : 1200);
}, 700);
// Long enough on screen for dash to have noted the place.
setInterval(() => {
  if (document.hidden || second || localStorage.opened) return;
  localStorage.opened = 'yes';
  setTimeout(() => location.href = '?second', 5000);
}, 200);
</script>"#;

/// Reports whether the page thinks that the user has clicked in it.
const UNTOUCHED: &str = r#"<!doctype html><title>untouched</title><body><script>
setInterval(() => document.title = 'clicked ' + navigator.userActivation.hasBeenActive, 500);
</script>"#;

/// Says which keys it gets and how large it is drawn.
const KEYS: &str = r#"<!doctype html><title>keys</title><style>body { height: 5000px }</style>
<h1>Keys</h1><script>
let all = '';
const say = () => document.title = 'keys ' + (all || 'none') + ' at ' + Math.round(devicePixelRatio * 100);
addEventListener('keydown', event => { all += event.key.toLowerCase().replace('arrow', '-'); say(); });
setInterval(say, 150);
say();
</script>"#;

/// Reports when it is on screen again.
const WAKE: &str = r#"<!doctype html><title>wake</title><body><script>
let shown = 0;
const report = () => requestAnimationFrame(() => document.title = 'painted ' + ++shown);
document.addEventListener('visibilitychange', () => document.hidden || report());
document.hidden || report();
</script>"#;

/// Shows whether scripts run, and whether page state survives sleep.
const COUNTER: &str = r#"<!doctype html><title>count 0</title><body><script>
let count = 0;
setInterval(() => document.title = 'count ' + ++count, 250);
</script>"#;

/// Loads many small files in turn and reports the average time of each.
const REQUESTS: &str = r#"<!doctype html><title>working</title><body><script>
(async () => {
  for (let i = 0; i < 50; i++) await (await fetch('/warm?' + i)).text();
  const start = performance.now();
  for (let i = 0; i < COUNT; i++) await (await fetch('/file?' + i)).text();
  document.title = 'us-per-request ' + Math.round((performance.now() - start) * 1000 / COUNT);
})();
</script>"#;

/// Tells how many letters it got: in the name, the password, a password field that nobody
/// can see, and the same page of another site in a frame.
/// Goes on by itself once both fields were typed into.
const SIGN_IN: &str = r#"<!doctype html><title>sign in</title>
<form action=/inside><input name=user autocomplete=username autofocus>
<input name=pass type=password autocomplete=current-password><button>Go</button></form><script>
const form = document.forms[0];
form.user.oninput = () => { form.pass.focus(); document.title = 'name'; };
form.pass.oninput = () => setTimeout(() => form.requestSubmit(), 300);
</script>"#;

const LOGIN: &str = r#"<!doctype html><title>login</title>
<form><input name=n autocomplete=username> <input name=p type=password>
<input name=h type=password style="position:absolute;opacity:0"></form><script>
const form = document.forms[0];
// Where the form says that it would send. Nothing sends it.
const goes = {
    '?plain': 'http://plain.example/', '?away': 'https://elsewhere.example/in',
    '?script': 'javascript:void(0)', '?here': '/login',
}[location.search];
if (goes) form.action = goes;
if (location.search === '?button')
    form.insertAdjacentHTML('beforeend', '<button formaction="https://elsewhere.example/in">Go</button>');
if (location.search === '?hidden') {
    form.action = 'http://plain.example/';
    form.insertAdjacentHTML('beforeend', '<input type=hidden name=getAttribute><input type=hidden name=action>');
}
let framed = 0;
const tell = () => {
    const sizes = [form.n, form.p, form.h].map(field => field.value.length);
    if (parent === window) document.title = 'login ' + sizes.join(' ') + ' ' + framed;
    else parent.postMessage(sizes[0] + sizes[1] + sizes[2], '*');
};
onmessage = event => { framed = event.data; tell(); };
form.oninput = tell;
tell();
if (parent === window) {
    const other = location.hostname === 'localhost' ? '127.0.0.1' : 'localhost';
    const frame = document.createElement('iframe');
    frame.src = 'http://' + other + ':' + location.port + '/login';
    document.body.append(frame);
}
</script>"#;
