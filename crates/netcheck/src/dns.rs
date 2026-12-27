//! Asks another name service for the same name, only after the user agreed.
//!
//! The answer comes from the network, so every length in it is checked.

use std::{
    collections::hash_map::RandomState,
    hash::{BuildHasher, Hasher},
    net::{IpAddr, Ipv4Addr, UdpSocket},
    time::Duration,
};

/// Cloudflare's public one, and what to call it.
pub const OTHER_SERVICE: (&str, &str) = ("1.1.1.1", "Cloudflare's 1.1.1.1");
const LIMIT: Duration = Duration::from_secs(3);
const TRIES: usize = 2;

const HEADER: usize = 12;
const NO_SUCH_NAME: u8 = 3;
const ADDRESS: u16 = 1;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Other {
    Found(Vec<Ipv4Addr>),
    NoSuchName,
    NoAnswer,
}

impl Other {
    /// What it means, next to what this PC's own service said.
    pub fn explain(&self, own_found: bool) -> &'static str {
        match (self, own_found) {
            (Self::Found(_), true) => {
                "The other name service knows this site too, so names are not the cause."
            }
            (Self::Found(_), false) => {
                "The other name service knows this site, and yours does not. Yours is out of \
                 date, broken, or blocks this site on purpose, as some workplaces, schools and \
                 parental controls do. You can choose another one in Windows Settings, under \
                 Network."
            }
            (Self::NoSuchName, true) => {
                "The other name service does not know this site. It may exist only in your own \
                 network, or have just moved."
            }
            (Self::NoSuchName, false) => {
                "The other name service does not know this site either. The address is most \
                 likely misspelled, or the site is gone."
            }
            (Self::NoAnswer, _) => {
                "The other name service did not answer. Your network may not allow asking it, so \
                 this says nothing about the site."
            }
        }
    }
}

/// Takes up to six seconds. Only the name of the site is sent.
pub fn compare(host: &str) -> Other {
    let id = RandomState::new().build_hasher().finish() as u16;
    let Some(question) = question(id, host) else {
        return Other::NoSuchName;
    };
    ask(&question, OTHER_SERVICE.0, 53).unwrap_or(Other::NoAnswer)
}

fn ask(question: &[u8], server: &str, port: u16) -> Option<Other> {
    let server: IpAddr = server.parse().ok()?;
    let socket = UdpSocket::bind("0.0.0.0:0").ok()?;
    // From now on Windows drops what comes from anyone else.
    socket.connect((server, port)).ok()?;
    socket.set_read_timeout(Some(LIMIT)).ok()?;
    let mut answer = [0; 1500];
    for _ in 0..TRIES {
        socket.send(question).ok()?;
        if let Ok(size) = socket.recv(&mut answer)
            && let Some(other) = read(question, &answer[..size])
        {
            return Some(other);
        }
    }
    None
}

/// `None` if it cannot be a name.
fn question(id: u16, host: &str) -> Option<Vec<u8>> {
    let host = host.trim_end_matches('.');
    if !host.is_ascii() || host.len() > 253 {
        return None;
    }
    let mut out = Vec::with_capacity(HEADER + host.len() + 6);
    out.extend(id.to_be_bytes());
    // One question, and the server should look it up for us.
    out.extend([1, 0, 0, 1, 0, 0, 0, 0, 0, 0]);
    for label in host.split('.') {
        let length = u8::try_from(label.len()).ok();
        out.push(length.filter(|length| (1..64).contains(length))?);
        out.extend(label.bytes());
    }
    out.push(0);
    out.extend([0, 1, 0, 1]);
    Some(out)
}

fn number(data: &[u8], at: usize) -> Option<u16> {
    let bytes = data.get(at..at.checked_add(2)?)?;
    Some(u16::from_be_bytes([bytes[0], bytes[1]]))
}

/// The place after a name. A pointer to an earlier name is its last part.
fn after_name(data: &[u8], mut at: usize) -> Option<usize> {
    loop {
        match *data.get(at)? {
            0 => return Some(at + 1),
            length if length & 0xc0 == 0xc0 => return Some(at + 2),
            length if length & 0xc0 == 0 => at += 1 + usize::from(length),
            _ => return None,
        }
    }
}

/// `None` if it is not an answer to this question.
fn read(question: &[u8], answer: &[u8]) -> Option<Other> {
    let (asked, said) = (question.get(HEADER..)?, answer.get(HEADER..)?);
    let same = answer.get(..2)? == &question[..2]
        && answer[2] & 0x80 != 0
        && number(answer, 4)? == 1
        && said.len() >= asked.len()
        && said[..asked.len()].eq_ignore_ascii_case(asked);
    if !same {
        return None;
    }
    match answer[3] & 0x0f {
        0 => {}
        NO_SUCH_NAME => return Some(Other::NoSuchName),
        // It could not or would not say.
        _ => return Some(Other::NoAnswer),
    }
    let mut at = question.len();
    let mut found = Vec::new();
    for _ in 0..number(answer, 6)? {
        at = after_name(answer, at)?;
        let kind = number(answer, at)?;
        let length = usize::from(number(answer, at + 8)?);
        let data = answer.get(at + 10..at + 10 + length)?;
        if kind == ADDRESS
            && let Ok(four) = <[u8; 4]>::try_from(data)
        {
            found.push(Ipv4Addr::from(four));
        }
        at += 10 + length;
    }
    // A name without an address leads nowhere.
    Some(if found.is_empty() {
        Other::NoSuchName
    } else {
        Other::Found(found)
    })
}

/// For the fuzzer, see `fuzz/README.md`. Not in any normal build.
#[cfg(fuzzing)]
pub fn fuzz(data: &[u8]) {
    if let Some(question) = question(0x1234, "www.a.example") {
        let _ = read(&question, data);
    }
    if let Ok(text) = std::str::from_utf8(data) {
        let _ = question(1, text);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn answer(question: &[u8], code: u8, records: &[(u16, &[u8])]) -> Vec<u8> {
        let mut out = question.to_vec();
        out[2] = 0x81;
        out[3] = 0x80 | code;
        out[7] = records.len() as u8;
        for (kind, data) in records {
            out.extend([0xc0, 12]);
            out.extend(kind.to_be_bytes());
            out.extend([0, 1, 0, 0, 0, 60]);
            out.extend((data.len() as u16).to_be_bytes());
            out.extend(*data);
        }
        out
    }

    #[test]
    fn answers_are_read() {
        let asked = question(7, "www.a.example").unwrap();
        let alias: &[u8] = &[1, b'b', 0xc0, 16];
        let good = answer(&asked, 0, &[(5, alias), (1, &[1, 2, 3, 4])]);
        let found = Other::Found(vec![Ipv4Addr::new(1, 2, 3, 4)]);
        assert_eq!(read(&asked, &good), Some(found));
        assert_eq!(
            read(&asked, &answer(&asked, 3, &[])),
            Some(Other::NoSuchName)
        );
        assert_eq!(
            read(&asked, &answer(&asked, 0, &[(5, alias)])),
            Some(Other::NoSuchName)
        );
        assert_eq!(read(&asked, &answer(&asked, 5, &[])), Some(Other::NoAnswer));
    }

    #[test]
    fn wrong_and_broken_answers_are_refused() {
        let asked = question(7, "a.example").unwrap();
        let good = answer(&asked, 0, &[(1, &[1, 2, 3, 4]), (1, &[5, 6, 7, 8])]);
        for size in 0..good.len() {
            assert_eq!(read(&asked, &good[..size]), None, "{size}");
        }
        // The question itself, another number, another name.
        assert_eq!(read(&asked, &asked), None);
        assert_eq!(read(&question(8, "a.example").unwrap(), &good), None);
        assert_eq!(read(&question(7, "b.example").unwrap(), &good), None);
        // Any single byte may be anything.
        for at in 0..good.len() {
            for value in [0, 1, 63, 64, 128, 192, 255] {
                let mut bad = good.clone();
                bad[at] = value;
                read(&asked, &bad);
            }
        }
    }

    #[test]
    fn nonsense_is_not_asked() {
        for host in ["", "a..b", "ä.example", &"a".repeat(64), &"a.".repeat(200)] {
            assert!(question(1, host).is_none(), "{host}");
        }
    }

    #[test]
    fn a_silent_service_is_no_answer() {
        let silent = UdpSocket::bind("127.0.0.1:0").unwrap();
        let port = silent.local_addr().unwrap().port();
        let asked = question(7, "a.example").unwrap();
        let answers = std::thread::spawn(move || {
            let mut data = [0; 600];
            let (size, from) = silent.recv_from(&mut data).unwrap();
            // A liar first, then the real answer to the second try.
            let mut lie = answer(&data[..size], 0, &[(1, &[6, 6, 6, 6])]);
            lie[0] ^= 0xff;
            silent.send_to(&lie, from).unwrap();
            let (size, from) = silent.recv_from(&mut data).unwrap();
            let good = answer(&data[..size], 0, &[(1, &[1, 2, 3, 4])]);
            silent.send_to(&good, from).unwrap();
        });
        let found = ask(&asked, "127.0.0.1", port);
        assert_eq!(found, Some(Other::Found(vec![Ipv4Addr::new(1, 2, 3, 4)])));
        answers.join().unwrap();
    }
}
