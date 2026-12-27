//! `bench everyday`: files in folders by their kind, files that are there already, checksums,
//! and the links of a page.

use std::{
    io::{BufRead, BufReader, Write},
    net::{TcpListener, TcpStream},
    thread,
    time::{Duration, Instant},
};

use anyhow::{Result, ensure};

use crate::{
    Dash, Profile,
    choices::Test,
    downloads::{Place, wait_done},
    keep::Log,
    leave::{Checks, print},
};

const RIGHT: &str = "0c70022fc37e6c83977f93693650a2e68963551acfdf512828018fdb4988a492";
const WRONG: &str = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";

/// Pictures, papers and films open in the page unless dash asks for the file.
const PAGE: &str = r#"<!doctype html><title>Shelf</title><base href="/files/">
<a href="one.png">A picture</a><a href="one.png#again">The same</a>
<a href="two%20words.pdf">Paper</a><a href="film.mp4">Film</a>
<a href="../report?id=1" download>Report</a><a href="gone.zip">Gone</a>
<a href="/page">This page</a><a href="mailto:a@b.example">Mail</a>
<a href="javascript:alert(1)">Script</a><a href="http://[bad">Bad</a>
<a href="/hop/late.txt">Moved</a><a href="page.md">Not really a file</a>"#;

fn answer(mut stream: TcpStream) -> std::io::Result<()> {
    let mut lines = BufReader::new(stream.try_clone()?);
    let mut first = String::new();
    lines.read_line(&mut first)?;
    let mut visitor = false;
    loop {
        let mut line = String::new();
        if lines.read_line(&mut line)? < 3 {
            break;
        }
        visitor |= line
            .to_lowercase()
            .starts_with("referer: http://127.0.0.1:");
    }
    let path = first.split(' ').nth(1).unwrap_or_default();
    // Some sites hang up on everyone who does not come from one of their pages.
    if path == "/files/one.png" && !visitor {
        return Ok(());
    }
    let (code, more, body): (_, _, Vec<u8>) = match path {
        "/page" => ("200 OK", "Content-Type: text/html", PAGE.into()),
        "/files/one.png" => ("200 OK", "Content-Type: image/png", vec![1; 1000]),
        "/files/two%20words.pdf" => (
            "200 OK",
            "Content-Type: application/pdf\r\nContent-Disposition: inline; filename=\"named.pdf\"",
            vec![2; 2000],
        ),
        "/files/film.mp4" => ("200 OK", "Content-Type: video/mp4", vec![3; 3000]),
        "/report?id=1" => (
            "200 OK",
            "Content-Type: text/csv\r\nContent-Disposition: attachment; filename=\"report.csv\"",
            vec![b'4'; 4000],
        ),
        "/hop/late.txt" => ("302 Found", "Location: /files/late.txt", Vec::new()),
        "/files/late.txt" => ("200 OK", "Content-Type: text/plain", vec![b'5'; 5000]),
        // A page although its name says otherwise.
        "/files/page.md" => ("200 OK", "Content-Type: text/html", b"<p>Hello".to_vec()),
        _ => ("404 Not Found", "Content-Type: text/html", b"gone".to_vec()),
    };
    write!(
        stream,
        "HTTP/1.1 {code}\r\n{more}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    )?;
    stream.write_all(&body)
}

fn serve() -> Result<u16> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let port = listener.local_addr()?.port();
    thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            thread::spawn(move || answer(stream));
        }
    });
    Ok(port)
}

/// Every file below the folder, such as "Pictures/one.png 1000".
fn files(place: &Place) -> Result<String> {
    let mut found = Vec::new();
    let mut folders = vec![place.folder.clone()];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder)? {
            let entry = entry?;
            if entry.file_type()?.is_dir() {
                folders.push(entry.path());
                continue;
            }
            let path = entry.path();
            let name = path.strip_prefix(&place.folder)?.to_string_lossy();
            found.push(format!(
                "{} {}",
                name.replace('\\', "/"),
                entry.metadata()?.len()
            ));
        }
    }
    found.sort();
    Ok(found.join(", "))
}

/// Brings a file with bookmarks twice, dash's own list back, and files that are too large.
fn bookmarks(port: u16) -> Result<Checks> {
    let home = Profile::new()?;
    let mut test = Test::start(port, &home.0, &["untouched"])?;
    let path = |name: &str| home.0.join(name).to_string_lossy().into_owned();
    let list = |links: usize| {
        let links = (0..links)
            .map(|at| format!("<DT><A HREF=\"https://a.example/{at}\">Page {at}</A>\n"))
            .collect::<String>();
        format!("<!DOCTYPE NETSCAPE-Bookmark-file-1><DL><p>\n{links}</DL><p>")
    };
    std::fs::write(path("few.html"), list(3))?;
    std::fs::write(path("more.html"), list(4))?;
    std::fs::write(path("most.html"), list(50_000))?;
    std::fs::write(path("too-many.html"), list(50_001))?;
    std::fs::File::create(path("huge.html"))?.set_len((64 << 20) + 1)?;
    let mut checks = Checks::new();
    let mut bring = |what, name: &str, expected| -> Result<()> {
        let start = Instant::now();
        test.tell(&format!("import {}", path(name)))?;
        let said = test.wait("moving file ")?.replace("moving file ", "");
        println!("{what}: {:.2} s", start.elapsed().as_secs_f64());
        if name == "few.html" {
            test.run(&[&format!("export {}", path("own.html"))])?;
        }
        checks.push((what, said, expected));
        Ok(())
    };
    bring("a file of bookmarks", "few.html", "Imported 3 bookmarks.")?;
    let same = "Nothing new: you already have all 3 bookmarks in that file.";
    bring("the same file again", "few.html", same)?;
    bring("what dash wrote itself", "own.html", same)?;
    let one = "Imported 1 bookmark. Skipped 3 that you already have.";
    bring("one more in it", "more.html", one)?;
    bring(
        "too many",
        "too-many.html",
        "That file has more than 50,000 bookmarks, too many for dash. Nothing was imported. \
         Export fewer folders and try again.",
    )?;
    bring(
        "a huge file",
        "huge.html",
        "That file is larger than 64 MB, too large for a list of bookmarks. Nothing was imported.",
    )?;
    bring(
        "as many as dash takes",
        "most.html",
        "Imported 49,996 bookmarks. Skipped 4 that you already have.",
    )?;
    // The list is open with all of them, and dash still answers.
    test.tell("bookmarks")?;
    let start = Instant::now();
    let screen = test.is("screen")?;
    println!(
        "a list of 50,000 opens in {:.2} s",
        start.elapsed().as_secs_f64()
    );
    checks.push(("the list opens", screen, "screen Bookmarks"));
    let quick = start.elapsed() < Duration::from_secs(1);
    checks.push(("and is quick", quick.to_string(), "true"));
    test.close()?;
    Ok(checks)
}

pub fn run() -> Result<()> {
    print(bookmarks(crate::site::serve()?)?)?;
    let port = serve()?;
    let place = Place::new()?;
    let (mut dash, mut log) = place.start(crate::site::serve()?, &[])?;
    log.wait(&dash, "settled")?;
    let mut checks = Checks::new();

    // The links of a page.
    dash.tell(&format!("open http://127.0.0.1:{port}/page"))?;
    log.wait(&dash, "title 2 Shelf")?;
    log.wait(&dash, "loaded 2 true")?;
    dash.tell("sort-files on")?;
    dash.tell("links")?;
    checks.push((
        "links that lead to files",
        log.wait(&dash, "links ")?,
        "links 7 of 8, 0 chosen",
    ));
    dash.tell("links-of Pictures")?;
    checks.push((
        "only pictures",
        log.wait(&dash, "links ")?,
        "links 1 of 8, 0 chosen",
    ));
    dash.tell("links-of files")?;
    log.wait(&dash, "links ")?;
    dash.tell("links-tick")?;
    checks.push((
        "all ticked",
        log.wait(&dash, "links ")?,
        "links 7 of 8, 7 chosen",
    ));
    let begin = Instant::now();
    dash.tell("links-get")?;
    wait_done(&dash, &mut log, 5)?;
    println!("five files after {:.1} s", begin.elapsed().as_secs_f64());
    let failed = |log: &Log| {
        let line = |name: &str| log.0.iter().any(|line| line.starts_with(name));
        line("file 5 failed") && line("file 7 failed")
    };
    while !failed(&log) {
        ensure!(begin.elapsed() < Duration::from_secs(40), "{:#?}", log.0);
        log.quiet(&dash, 100);
    }
    println!("all known after {:.1} s", begin.elapsed().as_secs_f64());
    let all = "Documents/late.txt 5000, Documents/named.pdf 2000, Documents/report.csv 4000, \
               Pictures/one.png 1000, Videos/film.mp4 3000";
    checks.push(("files in their folders", files(&place)?, all));

    finish(dash, log, place, checks, port)
}

fn finish(mut dash: Dash, mut log: Log, place: Place, mut checks: Checks, port: u16) -> Result<()> {
    // Of 2000 times the byte 2, and of nothing.
    for (sum, what) in [(RIGHT, "same"), (WRONG, "different"), ("", "alone")] {
        dash.tell(&format!("checksum 2 {sum}"))?;
        let says = log.wait(&dash, "checksum 2 ")?;
        checks.push((what, says.replace("checksum 2 ", ""), what));
    }
    // Without folders again.
    dash.tell("sort-files off")?;
    dash.tell(&format!("open http://127.0.0.1:{port}/report?id=1"))?;
    // The same file as before.
    let noticed = log.wait(&dash, "file 8 is there already").is_ok();
    checks.push(("the same file is noticed", noticed.to_string(), "true"));
    log.quiet(&dash, 1000);
    let there = files(&place)?.split(", ").any(|it| it == "report.csv 4000");
    checks.push(("the usual folder", there.to_string(), "true"));
    let end = Instant::now() + Duration::from_secs(10);
    dash.tell("quit")?;
    dash.ended_within(end - Instant::now())?;
    print(checks)
}
