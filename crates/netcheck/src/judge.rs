//! Turns measurements into a mark for each step, and one answer.

use std::{net::IpAddr, time::Duration};

use windows::Win32::Networking::WinHttp::{
    ERROR_WINHTTP_NAME_NOT_RESOLVED, ERROR_WINHTTP_TIMEOUT,
    WINHTTP_CALLBACK_STATUS_FLAG_CERT_CN_INVALID, WINHTTP_CALLBACK_STATUS_FLAG_CERT_DATE_INVALID,
    WINHTTP_CALLBACK_STATUS_FLAG_CERT_REVOKED, WINHTTP_CALLBACK_STATUS_FLAG_INVALID_CA,
};

use crate::{Connect, Facts, Finding, Internet, LookUp, State, Step, Target, http::Failure};

/// One sentence or two on what is wrong, and what helps.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Verdict {
    /// The step to mark. `None` if nothing is wrong.
    pub at: Option<Step>,
    /// A few words for the head of the page.
    pub title: &'static str,
    pub answer: String,
    pub fix: String,
    /// Another name service could tell more.
    pub ask_other: bool,
}

fn ms(time: Duration) -> String {
    match time.as_millis() {
        0 => "under 1 ms".into(),
        time => format!("{time} ms"),
    }
}

fn list(addresses: &[IpAddr]) -> String {
    const SHOWN: usize = 6;
    let shown = addresses.iter().take(SHOWN).map(IpAddr::to_string);
    let text = shown.collect::<Vec<_>>().join(", ");
    match addresses.len().saturating_sub(SHOWN) {
        0 => text,
        more => format!("{text} and {more} more"),
    }
}

/// Certificate trouble has flags. Everything else that ends the handshake has not.
fn is_certificate(failure: Failure) -> bool {
    failure.certificate != 0
}

/// The fault that explains a bad certificate best. There can be several at once.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Fault {
    Withdrawn,
    OtherSite,
    Expired,
    /// Made by the site itself, or by an issuer that Windows does not trust.
    Own,
    Other,
}

fn fault(near: bool, flags: u32) -> Fault {
    let is = |flag| flags & flag != 0;
    if is(WINHTTP_CALLBACK_STATUS_FLAG_CERT_REVOKED) {
        Fault::Withdrawn
    } else if near && is(WINHTTP_CALLBACK_STATUS_FLAG_INVALID_CA) {
        // Most routers have all of these faults, and this is the reason for the others.
        Fault::Own
    } else if is(WINHTTP_CALLBACK_STATUS_FLAG_CERT_CN_INVALID) {
        Fault::OtherSite
    } else if is(WINHTTP_CALLBACK_STATUS_FLAG_CERT_DATE_INVALID) {
        Fault::Expired
    } else if is(WINHTTP_CALLBACK_STATUS_FLAG_INVALID_CA) {
        Fault::Own
    } else {
        Fault::Other
    }
}

fn certificate_words(near: bool, flags: u32) -> &'static str {
    match fault(near, flags) {
        Fault::Withdrawn => "Withdrawn by whoever issued it",
        Fault::OtherSite if near => "Made for another name",
        Fault::OtherSite => "Made for another site",
        Fault::Expired => "Expired, or not valid yet",
        Fault::Own if near => "Made by the device itself",
        Fault::Own => "Not from an issuer that Windows trusts",
        Fault::Other => "Not valid",
    }
}

/// What an answer means, or `None` if the site works.
fn status_words(status: u16) -> Option<&'static str> {
    match status {
        429 => Some("asks this PC to wait, after too many requests"),
        401 | 403 | 451 => Some("refuses to show itself to this PC"),
        500..=599 => Some("has a fault of its own"),
        _ => None,
    }
}

pub fn finding(step: Step, target: &Target, facts: &Facts) -> Finding {
    let (state, note, detail) = match step {
        Step::Adapter => adapter(target, facts),
        Step::Gateway => gateway(facts),
        Step::Dns => dns(facts),
        Step::Internet => internet(facts),
        Step::Site => site(target, facts),
        Step::Certificate => certificate(target, facts),
        Step::Answer => answer(facts),
        Step::Proxy => proxy(facts),
    };
    Finding {
        step,
        state,
        note,
        detail,
    }
}

type Words = (State, String, String);

fn words(state: State, note: &str, detail: impl Into<String>) -> Words {
    (state, note.into(), detail.into())
}

fn skipped(note: &str) -> Words {
    words(State::Skipped, note, "")
}

fn adapter(target: &Target, facts: &Facts) -> Words {
    let detail = facts.adapters.iter().map(|adapter| {
        format!(
            "{}: {}; router {}; name service {}",
            adapter.name,
            list(&adapter.addresses),
            list(&adapter.routers),
            list(&adapter.name_services)
        )
    });
    let detail = detail.collect::<Vec<_>>().join("\n");
    if !facts.adapters.is_empty() {
        words(State::Good, "Connected to a network", detail)
    } else if target.is_near() {
        words(
            State::Unsure,
            "Not connected to a network",
            "no adapter is up",
        )
    } else {
        words(
            State::Broken,
            "Not connected to a network",
            "no adapter is up",
        )
    }
}

fn gateway(facts: &Facts) -> Words {
    match facts.gateway {
        Some(ping) => match ping.time {
            Some(time) => words(
                State::Good,
                "Answers",
                format!("{} answered in {}", ping.router, ms(time)),
            ),
            // Many routers never answer this, so it proves nothing alone.
            None => words(
                State::Unsure,
                "Stays silent, as some do",
                format!("{} did not answer an echo request", ping.router),
            ),
        },
        None if facts.adapters.is_empty() => skipped("Not reached"),
        None if facts.adapters.iter().all(|it| it.routers.is_empty()) => {
            words(State::Broken, "None found", "no adapter has a gateway")
        }
        None => skipped("Not needed for this site"),
    }
}

fn dns(facts: &Facts) -> Words {
    match &facts.dns {
        None => skipped("Not needed, the address is a number"),
        Some(Ok((addresses, time))) => words(
            State::Good,
            "Knows the site",
            format!("{} in {}", list(addresses), ms(*time)),
        ),
        // The proxy looks names up.
        Some(Err(error)) if facts.proxy.fixed.is_some() => words(
            State::Unsure,
            "Does not know the site, but the proxy may",
            format!("{error:?}"),
        ),
        Some(Err(LookUp::NoSuchName)) => words(
            State::Broken,
            "Does not know the site",
            "no such name, or no address",
        ),
        Some(Err(LookUp::NoAnswer)) => words(
            State::Broken,
            "Does not answer",
            "no answer in time, or a failure",
        ),
        Some(Err(LookUp::Other(code))) => {
            words(State::Broken, "Failed", format!("Windows error {code}"))
        }
    }
}

fn internet(facts: &Facts) -> Words {
    match (facts.internet, facts.clock_off) {
        (None, _) => skipped("Not needed for this site"),
        (Some(Internet::Yes), Some(off)) => words(
            State::Unsure,
            "Can be reached, but this PC's clock is wrong",
            format!("the clock is off by {} hours", off.as_secs() / 3600),
        ),
        (Some(Internet::Yes), None) => words(
            State::Good,
            "Can be reached",
            "Microsoft's test page answered",
        ),
        (Some(Internet::SignIn), _) => words(
            State::Broken,
            "This network wants you to sign in",
            "someone else answered for Microsoft's test page",
        ),
        (Some(Internet::No(failure)), _) => words(
            State::Broken,
            "Cannot be reached",
            format!(
                "Microsoft's test page failed, WinHTTP error {}",
                failure.code
            ),
        ),
    }
}

fn site(target: &Target, facts: &Facts) -> Words {
    if facts.proxy.fixed.is_some() {
        return skipped("Reached through the proxy");
    }
    match facts.site {
        None => skipped("Not reached"),
        Some(Ok((place, time))) => words(
            State::Good,
            "Answers",
            format!("{place} connected in {}", ms(time)),
        ),
        Some(Err(error)) => {
            let (note, detail) = match error {
                Connect::Refused => ("Refuses the connection", "refused".to_owned()),
                Connect::TimedOut => ("Does not answer", "no answer in time".to_owned()),
                Connect::Unreachable => ("No way leads there", "unreachable".to_owned()),
                Connect::Other(code) => ("Cannot be reached", format!("Windows error {code}")),
            };
            let detail = format!("port {}: {detail}", target.port);
            // Without IPv4 or IPv6 to a site, automatic settings may still know a way.
            words(State::Broken, note, detail)
        }
    }
}

fn certificate(target: &Target, facts: &Facts) -> Words {
    if !target.secure {
        return skipped("Not asked for: the address starts with http");
    }
    match facts.http {
        None => skipped("Not reached"),
        Some(Err(failure)) if is_certificate(failure) => words(
            State::Broken,
            certificate_words(target.is_near(), failure.certificate),
            format!(
                "WinHTTP error {}, certificate flags {:#x}",
                failure.code, failure.certificate
            ),
        ),
        Some(Err(failure)) => words(
            State::Unsure,
            "Could not be checked",
            format!("WinHTTP error {}", failure.code),
        ),
        Some(Ok(_)) => words(State::Good, "Is valid", "Windows trusts the certificate"),
    }
}

fn answer(facts: &Facts) -> Words {
    match facts.http {
        None => skipped("Not reached"),
        Some(Err(failure)) if is_certificate(failure) => skipped("Not asked"),
        Some(Err(failure)) => {
            let note = if failure.code == ERROR_WINHTTP_TIMEOUT {
                "None in time"
            } else {
                "The connection broke"
            };
            words(
                State::Broken,
                note,
                format!("WinHTTP error {}", failure.code),
            )
        }
        Some(Ok(status)) => {
            let detail = format!("HTTP {status} for the front page");
            match status_words(status) {
                None => words(State::Good, "The site works", detail),
                Some(what) if status >= 500 => {
                    words(State::Broken, &format!("The site {what}"), detail)
                }
                Some(what) => words(State::Unsure, &format!("The site {what}"), detail),
            }
        }
    }
}

fn proxy(facts: &Facts) -> Words {
    let proxy = &facts.proxy;
    match (&proxy.fixed, proxy.reachable) {
        (Some(address), Some(false)) => words(
            State::Broken,
            "Set in Windows, but does not answer",
            address.clone(),
        ),
        (Some(address), _) => words(State::Good, "In use, and answers", address.clone()),
        (None, _) if proxy.script => words(
            State::Good,
            "A script chooses one",
            "automatic setup script",
        ),
        (None, _) if proxy.automatic => {
            words(State::Good, "None set", "Windows looks for one by itself")
        }
        (None, _) => words(State::Good, "None set", ""),
    }
}

/// Heading, explanation and one thing to do. A device at home is judged by other rules than
/// a site on the internet: nobody issues certificates for "192.168.1.1".
fn bad_certificate(host: &str, near: bool, flags: u32) -> (&'static str, String, &'static str) {
    let fault = fault(near, flags);
    if fault == Fault::Withdrawn {
        return (
            "The certificate was withdrawn",
            format!("Whoever issued the certificate of {host} has declared it invalid."),
            "Leave this site, and do not enter a password. Only its owner can put this right.",
        );
    }
    if near {
        return if fault == Fault::Own {
            (
                "This device made its own certificate",
                format!(
                    "{host} is on this PC or in your own network. No issuer that Windows trusts \
                     has signed its certificate, which is usual for routers, printers and home \
                     servers."
                ),
                "If you know this device and this is your own network, choose \"See the \
                 details\" and go on from there. In a network of others, do not.",
            )
        } else if fault == Fault::OtherSite {
            (
                "The certificate is for another name",
                format!(
                    "{host} is on this PC or in your own network. Its certificate is valid, but \
                     for another name than the one you opened."
                ),
                "Open it by the name that its label or its instructions give, not by its number.",
            )
        } else if fault == Fault::Expired {
            (
                "The device's certificate has expired",
                format!(
                    "{host} is on this PC or in your own network. Its certificate has run out, \
                     or is not valid yet."
                ),
                "Check the date in the settings of the device, then restart it. Many then make \
                 a new certificate.",
            )
        } else {
            (
                "The device's certificate is not valid",
                format!(
                    "{host} is on this PC or in your own network. Windows cannot use its certificate."
                ),
                "Look for an update of the device.",
            )
        };
    }
    if fault == Fault::OtherSite {
        (
            "The certificate is for another site",
            format!(
                "What answers for {host} shows the certificate of another site. The address may \
                 be mistyped, the site may be set up wrongly, or someone may be in between."
            ),
            "Check every letter of the address. If it is right, do not enter a password until \
             the site's owner has fixed it.",
        )
    } else if fault == Fault::Expired {
        (
            "The site's certificate has expired",
            format!(
                "The certificate of {host} has run out, or is not valid yet. Most often its \
                 owner forgot to renew it."
            ),
            "Wait until the owner has renewed it. Until then, do not \
             enter a password.",
        )
    } else if fault == Fault::Own {
        (
            "Nobody vouches for this site",
            format!(
                "{host} made its certificate itself, or it is from an issuer that Windows does \
                 not trust. Anybody can make one like it, with any name."
            ),
            "Leave this site unless you know who runs it. If this happens with sites that you \
             use every day, someone in this network may be in between: use another network.",
        )
    } else {
        (
            "The certificate is not valid",
            format!("Windows cannot use the certificate of {host}."),
            "Do not enter a password there. Only the site's owner can put this right.",
        )
    }
}

pub fn verdict(target: &Target, facts: &Facts) -> Verdict {
    let host = &target.host;
    let make = |at: Option<Step>, title, answer: String, fix: &str| Verdict {
        at,
        title,
        answer,
        fix: fix.into(),
        ask_other: false,
    };
    let broken = |step, title, answer: &str, fix: &str| make(Some(step), title, answer.into(), fix);
    let near = target.is_near();
    if facts.adapters.is_empty() && !near {
        return broken(
            Step::Adapter,
            "You are offline",
            "This PC is not connected to any network.",
            "Turn on Wi-Fi or plug in the cable, and check that flight mode is off.",
        );
    }
    if facts.proxy.reachable == Some(false) {
        return broken(
            Step::Proxy,
            "The proxy does not answer",
            "Windows is told to go through a proxy, and that proxy does not answer.",
            "If you do not know of a proxy, turn it off in Windows Settings, under Network and \
             internet, Proxy. At work, ask whoever looks after the network.",
        );
    }
    let no_router = || facts.adapters.iter().all(|it| it.routers.is_empty());
    let silent_router = facts.gateway.is_some_and(|ping| ping.time.is_none());
    match facts.internet {
        Some(Internet::SignIn) => {
            return broken(
                Step::Internet,
                "This network wants a sign-in",
                "This network wants you to sign in before it lets you out.",
                "Open http://www.msftconnecttest.com/redirect in a new tab. The sign-in page of \
                 the hotel, café or train should appear.",
            );
        }
        Some(Internet::No(_)) if no_router() => {
            return broken(
                Step::Gateway,
                "There is no way out of this network",
                "This PC is connected, but nothing gave it a way to the internet.",
                "Disconnect from the network and connect again. If that does not help, restart \
                 the router.",
            );
        }
        // Names fail for both, and the router is there.
        Some(Internet::No(failure))
            if failure.code == ERROR_WINHTTP_NAME_NOT_RESOLVED
                && !silent_router
                && !matches!(facts.dns, Some(Ok(_))) =>
        {
            return Verdict {
                ask_other: true,
                ..broken(
                    Step::Dns,
                    "The name service does not answer",
                    "The name service of your network does not answer, so no site can be found.",
                    "Restart the router. If it stays like this, choose another name service (DNS) \
                     in Windows Settings, under Network and internet.",
                )
            };
        }
        // Reaching the site proves more than failing to reach the test page.
        Some(Internet::No(_)) if !matches!(facts.site, Some(Ok(_))) => {
            let answer = if silent_router {
                "Neither the router nor the internet behind it answers."
            } else {
                "Your router answers, but the internet behind it does not."
            };
            return broken(
                Step::Internet,
                "The internet does not answer",
                answer,
                "Restart the router and wait two minutes. If other devices are offline too, your \
                 internet provider has a fault.",
            );
        }
        _ => {}
    }
    if facts.proxy.fixed.is_none() {
        match facts.dns {
            Some(Err(LookUp::NoSuchName)) => {
                return Verdict {
                    ask_other: !near,
                    ..make(
                        Some(Step::Dns),
                        "This site was not found",
                        format!("Your name service does not know a site called {host}."),
                        "Check the spelling. If it is right, the site may be gone, or your name \
                         service may be out of date or block it.",
                    )
                };
            }
            Some(Err(_)) => {
                return Verdict {
                    ask_other: !near,
                    ..make(
                        Some(Step::Dns),
                        "This site could not be looked up",
                        format!("Your name service could not say where {host} is."),
                        "Try again in a minute. If it happens with many sites, restart the router.",
                    )
                };
            }
            _ => {}
        }
    }
    match facts.site {
        Some(Err(Connect::Refused)) => {
            return make(
                Some(Step::Site),
                "Nothing answers for this site",
                format!("The computer of {host} is there, but nothing answers for this site."),
                "The site is most likely down or being repaired. Try again later.",
            );
        }
        Some(Err(_)) => {
            return make(
                Some(Step::Site),
                "The site does not answer",
                format!("Everything up to {host} works, but its server does not answer."),
                "The site may be down. If friends can open it, a firewall or VPN may be in the \
                 way: turn the VPN off, or try another network.",
            );
        }
        _ => {}
    }
    match facts.http {
        Some(Err(failure)) if is_certificate(failure) => {
            if facts.clock_off.is_some() {
                return broken(
                    Step::Certificate,
                    "This PC's clock is wrong",
                    "This PC's clock is wrong, so certificates look as if they were not valid.",
                    "In Windows Settings, under Time and language, let Windows set the time.",
                );
            }
            let (title, answer, fix) = bad_certificate(host, near, failure.certificate);
            make(Some(Step::Certificate), title, answer, fix)
        }
        Some(Err(_)) => make(
            Some(Step::Answer),
            "The site does not answer properly",
            format!("{host} accepts the connection, but then does not answer properly."),
            "The site has a fault or is overloaded. Try again in a few minutes.",
        ),
        Some(Ok(status)) => match status_words(status) {
            Some(what) => make(
                Some(Step::Answer),
                "The fault is at the site",
                format!("The way to {host} works. The site itself {what} (error {status})."),
                if status == 429 {
                    "Wait a few minutes before you try again."
                } else if status < 500 {
                    "It may want you to sign in, or not serve your country or network."
                } else {
                    "Nothing on this PC can fix that. Try again later."
                },
            ),
            None => make(
                None,
                "It works now",
                format!("Everything on the way to {host} works now."),
                "Load the page again. If only one page of the site fails, that page may be gone.",
            ),
        },
        None => make(
            None,
            "Nothing is wrong on the way",
            "dash found nothing wrong on the way.".into(),
            "Load the page again.",
        ),
    }
}

#[cfg(test)]
mod tests {
    use std::net::Ipv4Addr;

    use super::*;
    use crate::{Ping, Proxy, pc::Adapter};

    const ROUTER: IpAddr = IpAddr::V4(Ipv4Addr::new(192, 168, 1, 1));
    const PLACE: IpAddr = IpAddr::V4(Ipv4Addr::new(9, 9, 9, 9));

    fn target() -> Target {
        Target::of("https://a.example/x").unwrap()
    }

    /// Everything works.
    fn good() -> Facts {
        let quick = Duration::from_millis(5);
        Facts {
            adapters: vec![Adapter {
                name: "Ethernet".into(),
                addresses: vec![ROUTER],
                routers: vec![ROUTER],
                name_services: vec![ROUTER],
            }],
            gateway: Some(Ping {
                router: ROUTER,
                time: Some(quick),
            }),
            dns: Some(Ok((vec![PLACE], quick))),
            internet: Some(Internet::Yes),
            clock_off: None,
            site: Some(Ok(((PLACE, 443).into(), quick))),
            http: Some(Ok(200)),
            proxy: Proxy::default(),
        }
    }

    fn failure(code: u32, certificate: u32) -> Failure {
        Failure { code, certificate }
    }

    #[track_caller]
    fn blames(step: Step, facts: &Facts) -> Verdict {
        let verdict = verdict(&target(), facts);
        assert_eq!(verdict.at, Some(step), "{verdict:?}");
        assert!(!verdict.fix.is_empty() && !verdict.title.is_empty());
        // The mark on the path must agree with the answer.
        let marked = finding(step, &target(), facts).state;
        assert!(
            matches!(marked, State::Broken | State::Unsure),
            "{marked:?}"
        );
        verdict
    }

    #[test]
    fn nothing_wrong_is_said_so() {
        let facts = good();
        assert_eq!(verdict(&target(), &facts).at, None);
        for step in Step::ALL {
            assert_eq!(
                finding(step, &target(), &facts).state,
                State::Good,
                "{step:?}"
            );
        }
        // Many routers do not answer.
        let mut facts = good();
        facts.gateway = facts.gateway.map(|ping| Ping { time: None, ..ping });
        assert_eq!(verdict(&target(), &facts).at, None);
        assert_eq!(
            finding(Step::Gateway, &target(), &facts).state,
            State::Unsure
        );
    }

    #[test]
    fn the_first_broken_step_is_blamed() {
        let offline = Facts {
            internet: Some(Internet::No(failure(ERROR_WINHTTP_NAME_NOT_RESOLVED, 0))),
            dns: Some(Err(LookUp::NoAnswer)),
            ..Default::default()
        };
        blames(Step::Adapter, &offline);

        let no_internet = |code| Facts {
            internet: Some(Internet::No(failure(code, 0))),
            dns: Some(Err(LookUp::NoAnswer)),
            site: None,
            http: None,
            ..good()
        };
        let mut no_router = no_internet(12029);
        no_router.gateway = None;
        no_router.adapters[0].routers.clear();
        blames(Step::Gateway, &no_router);
        blames(Step::Internet, &no_internet(12029));
        let names = blames(Step::Dns, &no_internet(ERROR_WINHTTP_NAME_NOT_RESOLVED));
        assert!(names.ask_other);

        let hotel = Facts {
            internet: Some(Internet::SignIn),
            ..good()
        };
        blames(Step::Internet, &hotel);
    }

    #[test]
    fn the_site_is_blamed_only_if_the_way_to_it_works() {
        let typo = Facts {
            dns: Some(Err(LookUp::NoSuchName)),
            site: None,
            http: None,
            ..good()
        };
        assert!(blames(Step::Dns, &typo).ask_other);
        for error in [
            Connect::Refused,
            Connect::TimedOut,
            Connect::Unreachable,
            Connect::Other(5),
        ] {
            let down = Facts {
                site: Some(Err(error)),
                http: None,
                ..good()
            };
            blames(Step::Site, &down);
        }
        for status in [403, 429, 500, 503] {
            let facts = Facts {
                http: Some(Ok(status)),
                ..good()
            };
            assert!(
                blames(Step::Answer, &facts)
                    .answer
                    .contains(&status.to_string())
            );
        }
        // The front page may be missing on a site that works.
        let facts = Facts {
            http: Some(Ok(404)),
            ..good()
        };
        assert_eq!(verdict(&target(), &facts).at, None);
        let broken = Facts {
            http: Some(Err(failure(12030, 0))),
            ..good()
        };
        blames(Step::Answer, &broken);
    }

    #[test]
    fn a_bad_certificate_is_explained_and_a_wrong_clock_is_noticed() {
        let expired = |clock_off| Facts {
            http: Some(Err(failure(
                12175,
                WINHTTP_CALLBACK_STATUS_FLAG_CERT_DATE_INVALID,
            ))),
            clock_off,
            ..good()
        };
        assert!(
            blames(Step::Certificate, &expired(None))
                .title
                .contains("expired")
        );
        let clock = blames(
            Step::Certificate,
            &expired(Some(Duration::from_secs(400 * 24 * 3600))),
        );
        assert!(clock.answer.contains("clock"));
        let other = Facts {
            http: Some(Err(failure(
                12175,
                WINHTTP_CALLBACK_STATUS_FLAG_CERT_CN_INVALID,
            ))),
            ..good()
        };
        assert!(
            blames(Step::Certificate, &other)
                .answer
                .contains("another site")
        );
    }

    #[test]
    fn each_bad_certificate_has_its_own_advice_and_so_have_devices_at_home() {
        let mut seen = std::collections::HashSet::new();
        for address in ["https://shop.example/", "https://192.168.1.1/"] {
            let target = Target::of(address).unwrap();
            for (flags, heading) in [
                (WINHTTP_CALLBACK_STATUS_FLAG_CERT_CN_INVALID, "for another"),
                (WINHTTP_CALLBACK_STATUS_FLAG_CERT_DATE_INVALID, "expired"),
                (WINHTTP_CALLBACK_STATUS_FLAG_INVALID_CA, ""),
            ] {
                let facts = Facts {
                    http: Some(Err(failure(12175, flags))),
                    ..good()
                };
                let verdict = verdict(&target, &facts);
                assert_eq!(verdict.at, Some(Step::Certificate));
                assert!(verdict.title.contains(heading), "{verdict:?}");
                assert!(verdict.answer.contains(&target.host));
                assert!(seen.insert(verdict.fix), "the same advice twice");
            }
        }
        // Only for a device at home is going on ever suggested.
        assert_eq!(seen.iter().filter(|it| it.contains("go on")).count(), 1);
        // A router has all faults at once.
        let all = WINHTTP_CALLBACK_STATUS_FLAG_CERT_CN_INVALID
            | WINHTTP_CALLBACK_STATUS_FLAG_CERT_DATE_INVALID
            | WINHTTP_CALLBACK_STATUS_FLAG_INVALID_CA;
        assert!(bad_certificate("router", true, all).0.contains("its own"));
        assert!(
            bad_certificate("a.example", false, all)
                .0
                .contains("another site")
        );
    }

    #[test]
    fn a_proxy_changes_what_counts() {
        let through = |reachable, http| Facts {
            proxy: Proxy {
                fixed: Some("10.0.0.1:8080".into()),
                reachable: Some(reachable),
                ..Default::default()
            },
            dns: Some(Err(LookUp::NoSuchName)),
            site: None,
            http,
            ..good()
        };
        assert_eq!(verdict(&target(), &through(true, Some(Ok(200)))).at, None);
        blames(Step::Proxy, &through(false, Some(Err(failure(12029, 0)))));
        let state = |step| finding(step, &target(), &through(true, Some(Ok(200)))).state;
        assert_eq!(
            (state(Step::Dns), state(Step::Site)),
            (State::Unsure, State::Skipped)
        );
    }

    #[test]
    fn a_site_in_the_own_network_needs_no_internet() {
        let target = Target::of("http://192.168.1.9/").unwrap();
        let facts = Facts {
            site: Some(Err(Connect::Refused)),
            ..Default::default()
        };
        assert_eq!(verdict(&target, &facts).at, Some(Step::Site));
        assert_eq!(
            finding(Step::Internet, &target, &facts).state,
            State::Skipped
        );
        assert_eq!(
            finding(Step::Certificate, &target, &facts).state,
            State::Skipped
        );
    }
}
