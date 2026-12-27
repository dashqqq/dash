//! A server that cannot prove who it is, and the vault on the pages behind it.
//!
//! The certificate is made in memory for one run. Nothing is added to Windows, and that is the
//! point: it stays one that nobody trusts.

use std::{
    fs,
    io::{Read, Write},
    net::TcpListener,
    sync::Arc,
    thread,
    time::Duration,
};

use anyhow::{Context, Result};
use rustls::{
    ServerConfig, ServerConnection, StreamOwned,
    pki_types::{PrivateKeyDer, PrivatePkcs8KeyDer},
};

use crate::{Profile, choices::Test, leave::Checks};

const PAGE: &str = "<title>login</title><h2>Sign in</h2><form><input name=n autocomplete=username>
    <input name=p type=password></form><script>setInterval(() => document.title = 'login '
    + document.forms[0].n.value.length + ' ' + document.forms[0].p.value.length, 100)</script>";

/// Answers every request with one page. Returns its port.
fn serve() -> Result<u16> {
    let made = rcgen::generate_simple_self_signed(vec!["localhost".to_owned()])?;
    let key = PrivateKeyDer::from(PrivatePkcs8KeyDer::from(made.signing_key.serialize_der()));
    // Without the newest key exchange, which does not matter here.
    #[allow(deprecated)]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let config = ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()?
        .with_no_client_auth()
        .with_single_cert(vec![made.cert.der().clone()], key)?;
    let config = Arc::new(config);
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let port = listener.local_addr()?.port();
    thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let config = config.clone();
            thread::spawn(move || -> Result<()> {
                stream.set_read_timeout(Some(Duration::from_secs(5)))?;
                let mut safe = StreamOwned::new(ServerConnection::new(config)?, stream);
                let mut head = Vec::new();
                let mut part = [0; 2048];
                while !head.ends_with(b"\r\n\r\n") {
                    match safe.read(&mut part)? {
                        0 => return Ok(()),
                        count => head.extend(&part[..count]),
                    }
                }
                write!(
                    safe,
                    "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\n\
                     Connection: close\r\n\r\n{PAGE}",
                    PAGE.len()
                )?;
                safe.conn.send_close_notify();
                Ok(safe.flush()?)
            });
        }
    });
    Ok(port)
}

/// In the release build, whose vault takes only encrypted sites. This one is encrypted, but
/// nobody knows by whom.
pub fn run(port: u16) -> Result<Checks> {
    let mut checks = Checks::new();
    let site = format!("https://localhost:{}", serve()?);
    let home = Profile::new()?;
    let export = home.0.join("export.csv");
    fs::write(
        &export,
        format!("url,username,password\r\n{site}/,someone,made-up-PASSMARK\r\n"),
    )?;
    let mut test = Test::start(port, &home.0, &["login"])?;
    test.tell("vault use on")?;
    test.wait("vault used true")?;
    test.tell(&format!("vault bring {}", export.display()))?;
    test.wait("vault brought 1")?;
    test.tell(&format!("open {site}/"))?;
    test.log.quiet(&test.dash, 1500);
    let tab = usize::try_from(test.tabs()?).context("no tabs")?;

    let mut look = |test: &mut Test, title: &'static str| -> Result<()> {
        checks.push((
            "the address bar",
            test.is("bar ")?,
            "bar Page(BadCertificate)",
        ));
        checks.push(("the key", test.is("key ")?, "key false"));
        for command in ["vault fill", "vault fill someone"] {
            test.tell(command)?;
            checks.push(("filling", test.wait("vault ")?, "vault not here"));
        }
        // Past dash's own check, to see whether the engine refuses too.
        test.tell(&format!("vault force {site}"))?;
        let forced = test.wait("vault ")?;
        checks.push(("filling by force", forced, "vault moved"));
        test.log.quiet(&test.dash, 400);
        checks.push(("the page", test.log.title(tab), title));
        Ok(())
    };
    look(&mut test, "nothing")?;
    test.tell("certificate-warning")?;
    test.log.quiet(&test.dash, 1500);
    look(&mut test, "Privacy error")?;
    // The engine's own warning lets everyone pass who types this. Its buttons move with every
    // version, and these letters have not changed for years.
    for letter in "thisisunsafe".chars() {
        test.tell(&format!("press {letter}"))?;
    }
    test.log.quiet(&test.dash, 2000);
    look(&mut test, "login 0 0")?;
    test.tell("reload")?;
    test.log.quiet(&test.dash, 1500);
    look(&mut test, "login 0 0")?;
    test.end(&home.0)?;
    Ok(checks)
}
