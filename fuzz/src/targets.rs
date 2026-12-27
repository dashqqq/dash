//! One for each reader, with something to begin from.

use std::{fs, path::Path};

pub struct Target {
    pub name: &'static str,
    pub run: fn(&[u8], &Path),
    pub seeds: fn() -> Vec<Vec<u8>>,
    pub words: &'static [&'static [u8]],
    /// The longest input.
    pub most: usize,
}

fn text(data: &[u8]) -> std::borrow::Cow<'_, str> {
    String::from_utf8_lossy(data)
}

fn list(all: &[&str]) -> Vec<Vec<u8>> {
    all.iter().map(|it| it.as_bytes().to_vec()).collect()
}

/// Films that `bench films` made: `DASH_FUZZ_FILMS` names their folder.
fn films() -> Vec<Vec<u8>> {
    let folder = std::env::var_os("DASH_FUZZ_FILMS").unwrap_or_default();
    let files = fs::read_dir(folder).into_iter().flatten().flatten();
    files
        .filter_map(|it| fs::read(it.path()).ok())
        .map(|mut it| {
            it.truncate(200 << 10);
            it
        })
        .collect()
}

fn page(data: &[u8], _: &Path) {
    let source = markdown::Source {
        title: text(&data[..data.len().min(100)]).into_owned(),
        url: "https://a.example/".into(),
    };
    let _ = markdown::file_name(&source.title);
    for part in [markdown::Part::Page, markdown::Part::Selection] {
        let _ = markdown::convert(&text(data), &source, part);
    }
}

/// The first byte says which of its files is this one.
fn chromium(data: &[u8], scratch: &Path) {
    let (first, rest) = data.split_first().unwrap_or((&0, &[]));
    let places = movein::Places {
        local: scratch.join("Local"),
        roaming: scratch.join("Roaming"),
    };
    let user_data = places.local.join("Google/Chrome/User Data");
    let profile = user_data.join("Default");
    if !profile.join("Sessions").exists() {
        fs::create_dir_all(profile.join("Sessions")).expect("a folder");
        fs::write(profile.join("Preferences"), "{}").expect("a file");
    }
    let file = match first % 4 {
        0 => user_data.join("Local State"),
        1 => profile.join("Bookmarks"),
        2 => profile.join("Preferences"),
        _ => profile.join("Sessions/Session_1"),
    };
    fs::write(file, rest).expect("a file");
    for source in movein::detect(&places) {
        let _ = movein::read(&source, scratch);
    }
}

fn firefox(data: &[u8], scratch: &Path) {
    let (first, rest) = data.split_first().unwrap_or((&0, &[]));
    let home = scratch.join("Roaming/Mozilla/Firefox");
    let profile = home.join("Profiles/a.default");
    let places = movein::Places {
        local: scratch.join("Local"),
        roaming: scratch.join("Roaming"),
    };
    let ini = home.join("profiles.ini");
    fs::create_dir_all(profile.join("sessionstore-backups")).expect("a folder");
    let usual = "[Profile0]\nName=default\nIsRelative=1\nPath=Profiles/a.default\n";
    let mut packed = b"mozLz40\0".to_vec();
    packed.extend((rest.len() as u32).to_le_bytes());
    if rest.len() < 15 {
        packed.push((rest.len() << 4) as u8);
    } else {
        packed.push(0xf0);
        let left = rest.len() - 15;
        packed.extend(vec![255; left / 255]);
        packed.push((left % 255) as u8);
    }
    packed.extend(rest);
    fs::write(&ini, usual).expect("a file");
    match first % 3 {
        0 => fs::write(&ini, rest),
        1 => fs::write(profile.join("search.json.mozlz4"), packed),
        _ => fs::write(profile.join("sessionstore.jsonlz4"), packed),
    }
    .expect("a file");
    for source in movein::detect(&places) {
        let _ = movein::read(&source, scratch);
    }
}

/// A file of a database with some changed bytes: place and value, again and again.
fn damage(data: &[u8], file: &Path, whole: &[u8]) {
    let mut bytes = whole.to_vec();
    for change in data.chunks_exact(4) {
        let at = u32::from_le_bytes([change[0], change[1], change[2], 0]) as usize % bytes.len();
        bytes[at] = change[3];
    }
    if data.len() % 4 == 3 {
        bytes.truncate(bytes.len() * usize::from(data[0]) / 256);
    }
    fs::write(file, bytes).expect("a file");
}

fn clear(file: &Path) {
    let folder = file.parent().expect("a folder");
    for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
        let _ = fs::remove_file(entry.path());
    }
}

fn database(data: &[u8], scratch: &Path) {
    static WHOLE: std::sync::OnceLock<Vec<u8>> = std::sync::OnceLock::new();
    let file = scratch.join("data/dash.db");
    fs::create_dir_all(scratch.join("data")).expect("a folder");
    clear(&file);
    let whole = WHOLE.get_or_init(|| {
        let (storage, _) = storage::Storage::open(file.clone()).expect("a new one");
        let store = storage.store();
        store.fill_for_test(50);
        store.save_setting("theme", "dark");
        store.add_visit("https://a.example/".into(), "A".into());
        drop(store);
        storage.close();
        let whole = fs::read(&file).expect("the file");
        clear(&file);
        whole
    });
    damage(data, &file, whole);
    storage::fuzz(&file);
}

pub const ALL: &[Target] = &[
    Target {
        name: "lists",
        run: |data, _| video::fuzz_list(&text(data)),
        seeds: || {
            list(&[
                "#EXTM3U\n#EXT-X-TARGETDURATION:4\n#EXT-X-MAP:URI=\"i.mp4\",BYTERANGE=\"10@0\"\n\
                 #EXTINF:4.0,\n#EXT-X-BYTERANGE:100@10\na.m4s\n#EXT-X-DISCONTINUITY\n\
                 #EXTINF:4,\nb.m4s\n#EXT-X-ENDLIST\n",
                "#EXTM3U\n#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"s\",DEFAULT=YES,URI=\"s.m3u8\"\n\
                 #EXT-X-STREAM-INF:BANDWIDTH=900000,AVERAGE-BANDWIDTH=1,RESOLUTION=640x360,\
                 CODECS=\"avc1.4d401e,mp4a.40.2\",AUDIO=\"s\"\np.m3u8\n",
                "<MPD type=\"static\" mediaPresentationDuration=\"PT10.5S\"><Period>\
                 <AdaptationSet mimeType=\"video/mp4\"><SegmentTemplate timescale=\"1000\" \
                 startNumber=\"1\" media=\"v-$RepresentationID$-$Number%05d$.m4s\" \
                 initialization=\"i.mp4\"><SegmentTimeline><S t=\"0\" d=\"4000\" r=\"-1\"/>\
                 </SegmentTimeline></SegmentTemplate><Representation id=\"1\" bandwidth=\"9000\" \
                 width=\"640\" height=\"360\" codecs=\"avc1.4d401e\"/></AdaptationSet></Period></MPD>",
                "<MPD type=\"static\" mediaPresentationDuration=\"PT1H2M\"><Period>\
                 <AdaptationSet contentType=\"audio\"><Representation id=\"1\" bandwidth=\"9\" \
                 mimeType=\"audio/mp4\" codecs=\"mp4a.40.2\"><BaseURL>a.mp4</BaseURL>\
                 <SegmentBase indexRange=\"1-2\"/><SegmentList duration=\"2\"><SegmentURL \
                 media=\"x\" mediaRange=\"0-5\"/></SegmentList></Representation></AdaptationSet>\
                 </Period></MPD>",
            ])
        },
        words: &[
            b"#EXTINF:", b"#EXT-X-KEY:METHOD=AES-128,URI=\"k\"", b"#EXT-X-BYTERANGE:",
            b"#EXT-X-MAP:URI=", b"#EXT-X-ENDLIST", b"#EXT-X-DISCONTINUITY\n",
            b"#EXT-X-STREAM-INF:", b"$Time$", b"$Number%09d$", b"$$", b"<S d=\"1\" r=\"99999999\"/>",
            b"<ContentProtection/>", b"timescale=\"0\"", b"duration=\"1\"", b"r=\"-1\"", b"PT", b"P1Y",
            b"<BaseURL>", b"</BaseURL>", b"presentationTimeOffset=\"5\"",
        ],
        most: 8 << 10,
    },
    Target {
        name: "films",
        run: |data, scratch| {
            let file = scratch.join("film");
            fs::write(&file, data).expect("a file");
            video::fuzz_track(&file);
        },
        seeds: films,
        words: &[
            b"moov", b"moof", b"mdat", b"trun", b"tfhd", b"tfdt", b"trex", b"stsd", b"avc1",
            b"avcC", b"mp4a", b"esds", b"encv", b"sinf", b"sidx", b"\x47\x40\x00\x10",
            b"\x00\x00\x01\xe0", b"\x00\x00\x01\x67", b"\xff\xf1\x50\x80",
        ],
        most: 256 << 10,
    },
    Target {
        name: "answers",
        run: |data, _| speed::fuzz(data),
        seeds: || {
            let mut note = b"dashdl1\n".to_vec();
            note.extend(3_u64.to_le_bytes());
            note.extend(1000_u64.to_le_bytes());
            note.extend(4_u32.to_le_bytes());
            note.extend(b"\"a1\"");
            note.extend(2_u32.to_le_bytes());
            for number in [0_u64, 100, 200, 300] {
                note.extend(number.to_le_bytes());
            }
            let mut all = list(&[
                "https://a.example:443/b?c\n../d#e",
                "http://[::1]:80/\n//b.example/",
                "bytes 0-99/1000\n",
                "Wed, 21 Oct 2015 07:28:00 GMT\n",
            ]);
            all.push(note);
            all
        },
        words: &[b"bytes ", b"https://", b"http://", b"//", b"[::1]", b":65536", b"@", b"GMT", b"-", b"/*"],
        most: 4 << 10,
    },
    Target {
        name: "gate",
        run: |data, _| engine::fuzz_gate(data),
        seeds: || {
            list(&[
                "CONNECT a.example:443 HTTP/1.1\r\nHost: a.example\r\n\r\n5\r\nhello\r\n0\r\n\r\n",
                "GET http://b.example:81/x?y HTTP/1.1\r\nConnection: close\r\n\
                 Content-Length: 5\r\nUpgrade: websocket\r\n\r\n5;a=b\r\nhello\r\n0\r\nA: b\r\n\r\n",
                "POST http://[::ffff:127.0.0.1]/ HTTP/1.1\r\nTransfer-Encoding: chunked\r\n\r\n",
            ])
        },
        words: &[
            b"\r\n", b"\r\n\r\n", b"CONNECT ", b"http://", b"[", b"]", b"Transfer-Encoding: chunked",
            b"Content-Length: ", b"ffffffffffffffff", b"127.1", b"0x7f000001", b"%31", b":",
        ],
        most: 70 << 10,
    },
    Target {
        name: "page",
        run: page,
        // As the script of dash describes a page: see `tree.rs`.
        seeds: || {
            list(&[
                r#"["article",{},["h1",{},"Title"],["p",{},"Some ",["a",{"href":"https://b.example/"},"link"]],["ul",{},["li",{},"one"],["li",{},"two"]],["table",{},["tr",{},["th",{},"a"],["td",{"colspan":"2"},"b"]]],["pre",{},["code",{"class":"language-rust"},"let a = `b`;"]],["img",{"src":"https://c.example/d.png","alt":"e"}]]"#,
                r#"["ol",{"start":"9"},["li",{},["blockquote",{},"a",["br",{}],"b"]],["li",{},["strong",{},"c"],["em",{},"*d*"]]]"#,
            ])
        },
        words: &[
            b"[\"p\",{},", b"[\"table\",{},", b"[\"tr\",{},", b"[\"td\",{\"rowspan\":\"1000\"},", b"[\"li\",{},",
            b"[\"ul\",{},", b"[\"pre\",{},", b"[\"blockquote\",{},", b"\"```\"", b"\"|\"", b"\"<b>\"", b"]", b"]]]",
            b"\\u0000", b"\\n", b"\"javascript:a\"",
        ],
        most: 16 << 10,
    },
    Target {
        name: "bookmarks",
        run: |data, _| ui::fuzz_bookmarks(&text(data)),
        seeds: || {
            list(&["<!DOCTYPE NETSCAPE-Bookmark-file-1>\n<TITLE>Bookmarks</TITLE>\n<DL><p>\n\
                <DT><H3 ADD_DATE=\"1700000000\" PERSONAL_TOOLBAR_FOLDER=\"true\">A &amp; B</H3>\n\
                <DL><p>\n<DT><A HREF=\"https://a.example/?b&#x26;c\" ADD_DATE=\"1\">&lt;C&gt;</A>\n\
                </DL><p>\n<DT><A HREF='javascript:1'>d</A>\n</DL><p>\n"])
        },
        words: &[
            b"<DL><p>", b"</DL><p>", b"<DT><H3>", b"</H3>", b"<DT><A HREF=\"https://a/\">", b"</A>",
            b"&#", b"&#x110000;", b"&#55296;", b"&amp;", b"&quot;", b"ADD_DATE=\"", b"<!--", b"-->",
        ],
        most: 16 << 10,
    },
    Target {
        name: "words",
        run: |data, _| ui::fuzz_words(&text(data)),
        seeds: || {
            list(&[
                "https://a.example/?q=%s\nhow to",
                "www.b.example\nHow to cook - Best Recipes | B\nMore - Best Recipes | B",
                "a.example/b\nhttps://a.example/b",
                "[::1]:80\nlocalhost",
                "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855  a.zip",
                "javascript:alert(1)\nfile:///C:/",
            ])
        },
        words: &[
            b"https://", b"%s", b"www.", b".com", b" - ", b" | ", b"@", b"\\", b"javascript:",
            b"view-source:", b"\xe2\x80\xae", b"xn--", b"\n", b"#", b"?",
        ],
        most: 2 << 10,
    },
    Target {
        name: "tabs",
        run: |data, _| movein::fuzz(data),
        seeds: || {
            let mut session = b"SNSS\x03\0\0\0".to_vec();
            session.extend(b"\x09\0\x00\x01\0\0\0\x01\0\0\0");
            session.extend(b"\x09\0\x02\x01\0\0\0\x00\0\0\0");
            let mut page = b"\x06".to_vec();
            page.extend(b"\x34\0\0\0\x01\0\0\0\0\0\0\0\x0a\0\0\0https://a/\0\0");
            page.extend(b"\x01\0\0\0a\0\0\0");
            session.extend((page.len() as u16).to_le_bytes());
            session.extend(page);
            let mut packed = b"mozLz40\0".to_vec();
            packed.extend(b"\x0c\0\0\0\x44abcd\x04\0\0");
            vec![
                session,
                packed,
                b"https://a.example/?q={searchTerms}&{google:RLZ}b=1".to_vec(),
            ]
        },
        words: &[b"SNSS\x03\0\0\0", b"mozLz40\0", b"\xf0\xff\xff", b"{searchTerms}", b"{google:", b"}"],
        most: 16 << 10,
    },
    Target {
        name: "chromium",
        run: chromium,
        seeds: || {
            list(&[
                "\0{\"profile\":{\"info_cache\":{\"Default\":{\"name\":\"Home\"},\"..\\\\x\":{}}}}",
                "\x01{\"roots\":{\"bookmark_bar\":{\"type\":\"folder\",\"name\":\"a\",\"children\":[\
                 {\"type\":\"url\",\"name\":\"b\",\"url\":\"https://a.example/\",\"date_added\":\"13300000000000000\"},\
                 {\"type\":\"folder\",\"name\":\"c\",\"children\":[]}]}}}",
                "\x02{\"default_search_provider_data\":{\"template_url_data\":{\"url\":\
                 \"https://a.example/?q={searchTerms}\"}}}",
                "\x03SNSS\x03\0\0\0",
            ])
        },
        words: &[
            b"\"type\":\"folder\"", b"\"children\":[", b"{\"type\":\"url\",\"url\":\"https://a/\"}", b"]}",
            b"\"date_added\":\"-9223372036854775808\"", b"[[[[[[[[", b"null",
        ],
        most: 8 << 10,
    },
    Target {
        name: "firefox",
        run: firefox,
        seeds: || {
            list(&[
                "\0[Install1]\nDefault=Profiles/a.default\n[Profile0]\nName=default\nIsRelative=1\n\
                 Path=Profiles/a.default\nDefault=1\n",
                "\x01{\"version\":10,\"engines\":[{\"id\":\"a\",\"_name\":\"A\",\"_urls\":[{\"template\":\
                 \"https://a.example/\",\"params\":[{\"name\":\"q\",\"value\":\"{searchTerms}\"}]}]}],\
                 \"metaData\":{\"defaultEngineId\":\"a\",\"current\":\"A\"}}",
                "\x02{\"windows\":[{\"tabs\":[{\"entries\":[{\"url\":\"https://a.example/\",\"title\":\"A\"}],\
                 \"index\":1,\"pinned\":true}]}]}",
            ])
        },
        words: &[
            b"\"index\":", b"\"entries\":[", b"\"tabs\":[", b"{\"url\":\"https://a/\"}", b"\"pinned\":true",
            b"Path=..\\..\\", b"IsRelative=0", b"[Profile1]\n", b"[[[[[[[[", b"null",
        ],
        most: 8 << 10,
    },
    Target {
        name: "passwords",
        run: |data, _| vault::fuzz(data),
        seeds: || {
            list(&[
                "url,username,password\nhttps://a.example/x,me,\"a,\"\"b\"\nhttp://b.example,you,c\n",
                "\"url\",\"username\",\"password\",\"httpRealm\",\"formActionOrigin\"\n\
                 \"https://a.example\",\"me\",\"b\",,\"https://a.example\"\n",
                "dash vault 1\n",
            ])
        },
        words: &[b"\"", b"\"\"", b",", b"\r\n", b"https://", b"username", b"password", b"\xef\xbb\xbf", b"\x01\0\0\0"],
        most: 4 << 10,
    },
    Target {
        name: "names",
        run: |data, _| netcheck::fuzz(data),
        seeds: || {
            let mut answer = b"\x12\x34\x81\x80\0\x01\0\x01\0\0\0\0\x03www\x01a\x07example\0\0\x01\0\x01".to_vec();
            answer.extend(b"\xc0\x0c\0\x01\0\x01\0\0\0\x05\0\x04\x01\x02\x03\x04");
            vec![answer, b"www.a.example".to_vec()]
        },
        words: &[b"\xc0\x0c", b"\0\x05\0\x01", b"\0\x01\0\x01", b"\x12\x34\x81\x80"],
        most: 2 << 10,
    },
    Target {
        name: "agent",
        run: |data, _| agent::fuzz(&text(data)),
        seeds: || {
            list(&[
                r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18"}}"#,
                r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"type","arguments":{"number":3,"text":"a","enter":true}}}"#,
                r#"{"jsonrpc":"2.0","id":"x","method":"tools/list"}"#,
                r#"{"tool":"wait","with":{"seconds":1e999,"text":"b"}}"#,
                r#"{"tool":"scroll","with":{"screens":-3}}"#,
                r#"{"text":"a","image":"b","failed":true}"#,
            ])
        },
        words: &[
            b"\"open\"", b"\"read\"", b"\"find\"", b"\"click\"", b"\"tabs\"", b"\"screenshot\"",
            b"\"number\":", b"\"from\":", b"\"tab\":", b"\"do\":\"close\"", b"null", b"-1", b"[]", b"{}",
        ],
        most: 4 << 10,
    },
    Target {
        name: "database",
        run: database,
        seeds: || {
            let mut dice = 1_u32;
            let mut all = vec![Vec::new()];
            for length in [4, 16, 64, 203, 400] {
                all.push(
                    (0..length)
                        .map(|_| {
                            dice = dice.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                            (dice >> 24) as u8
                        })
                        .collect(),
                );
            }
            all
        },
        words: &[b"\0\0\0\0", b"\x10\0\0\xff", b"\x12\0\0\x02", b"\x64\0\0\x05"],
        most: 1 << 10,
    },
];
