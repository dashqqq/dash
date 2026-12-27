//! The named pipe between the bridge and the window. One line of JSON each way at a time.

use std::{
    fs::File,
    io::{BufRead, BufReader, Read, Write},
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    sync::mpsc,
    time::Duration,
};

use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use windows::{
    Win32::{
        Foundation::{ERROR_PIPE_CONNECTED, HANDLE, HLOCAL, LocalFree},
        Security::{
            Authorization::{
                ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW,
                SDDL_REVISION_1,
            },
            GetTokenInformation, PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES, TOKEN_QUERY,
            TOKEN_USER, TokenUser,
        },
        Storage::FileSystem::{FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_DUPLEX},
        System::{
            Pipes::{
                ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe,
                GetNamedPipeServerProcessId, PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS,
                PIPE_TYPE_BYTE, PIPE_WAIT,
            },
            Threading::{GetCurrentProcess, OpenProcessToken},
        },
    },
    core::{HSTRING, PWSTR},
};

use crate::{Answer, Session, Tool};

/// A call is never longer than this.
const LONGEST_CALL: u64 = 1 << 20;
/// An answer can hold a picture.
const LONGEST_ANSWER: u64 = 64 << 20;

/// What the window hears about its agent.
pub enum Event {
    Connected,
    /// The answer goes back through the channel. Without one, the agent hears that it failed.
    Call(Tool, mpsc::Sender<Answer>),
    Gone,
}

/// Opens the pipe and waits for agents on a thread of its own, one after the other.
pub fn serve(session: &Session, tell: impl Fn(Event) + Send + 'static) -> Result<()> {
    let pipe = create(&session.pipe, 1, true)?;
    // Only now, because the bridge may come at once.
    session.publish()?;
    let session = session.clone();
    std::thread::Builder::new()
        .name("agent pipe".into())
        .spawn(move || {
            loop {
                if let Err(error) = connect(&pipe) {
                    tracing::warn!(%error, "the agent pipe ended");
                    return;
                }
                if let Err(error) = talk(&pipe, &session, &tell) {
                    tracing::info!(%error, "the agent has gone");
                }
                // SAFETY: A pipe of our own. The next agent can connect after this.
                let _ = unsafe { DisconnectNamedPipe(handle(&pipe)) };
            }
        })
        .context("no thread for the agent")?;
    Ok(())
}

fn handle(file: &File) -> HANDLE {
    HANDLE(file.as_raw_handle())
}

/// The first one of this name fails if someone else already has such a pipe.
pub(crate) fn create(name: &str, most: u32, first: bool) -> Result<File> {
    // Only this user, and only programs that are not locked in like the pages of a browser.
    let rules = format!("D:P(A;;GA;;;{})S:(ML;;NWNR;;;ME)", user()?);
    let mut descriptor = PSECURITY_DESCRIPTOR::default();
    // SAFETY: A valid out pointer. The string outlives the call.
    unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            &HSTRING::from(rules),
            SDDL_REVISION_1,
            &mut descriptor,
            None,
        )
    }
    .context("the rules for the pipe")?;
    let security = SECURITY_ATTRIBUTES {
        nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: descriptor.0,
        bInheritHandle: false.into(),
    };
    let mode = match first {
        true => PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE,
        false => PIPE_ACCESS_DUPLEX,
    };
    // SAFETY: The strings and structures outlive the call.
    let pipe = unsafe {
        CreateNamedPipeW(
            &HSTRING::from(name),
            mode,
            PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
            most,
            1 << 16,
            1 << 16,
            0,
            Some(&security),
        )
    };
    let error = windows::core::Error::from_thread();
    // SAFETY: The function above allocated it, and nothing uses it any more.
    unsafe { LocalFree(Some(HLOCAL(descriptor.0))) };
    if pipe.is_invalid() {
        return Err(error).context("could not create the pipe");
    }
    // SAFETY: A new handle that nothing else owns.
    Ok(File::from(unsafe { OwnedHandle::from_raw_handle(pipe.0) }))
}

/// The number of this Windows user, as text.
fn user() -> Result<String> {
    let mut token = HANDLE::default();
    // SAFETY: A valid out pointer. The handle is closed by `OwnedHandle`.
    let _owner = unsafe {
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token)?;
        OwnedHandle::from_raw_handle(token.0)
    };
    // Room for the structure and the longest number, aligned for both.
    let mut buffer = [0_u64; 32];
    let mut used = 0;
    let mut text = PWSTR::null();
    // SAFETY: The buffer is large enough, aligned, and its size is stated. The number points
    // into it. Windows allocates the text, which is freed here.
    unsafe {
        GetTokenInformation(
            token,
            TokenUser,
            Some(buffer.as_mut_ptr().cast()),
            size_of_val(&buffer) as u32,
            &mut used,
        )?;
        let user = &*buffer.as_ptr().cast::<TOKEN_USER>();
        ConvertSidToStringSidW(user.User.Sid, &mut text)?;
        let number = text.to_string();
        LocalFree(Some(HLOCAL(text.0.cast())));
        number.context("the number of this user")
    }
}

pub(crate) fn connect(pipe: &File) -> Result<()> {
    // SAFETY: A pipe of our own, used only by this thread.
    match unsafe { ConnectNamedPipe(handle(pipe), None) } {
        // It was faster.
        Err(error) if error.code() == ERROR_PIPE_CONNECTED.to_hresult() => Ok(()),
        result => result.context("waiting for the other side"),
    }
}

fn talk(pipe: &File, session: &Session, tell: &impl Fn(Event)) -> Result<()> {
    let mut lines = BufReader::new(pipe);
    let hello = line(&mut lines, 4096)?;
    let secret = hello.get("secret").and_then(Value::as_str);
    if !secret.is_some_and(|secret| session.is_right(secret)) {
        // Guessing takes too long this way.
        std::thread::sleep(Duration::from_millis(500));
        bail!("a wrong secret");
    }
    say(pipe, &json!({ "ok": true }))?;
    tell(Event::Connected);
    let mut result = Ok(());
    while result.is_ok() {
        result = answer_one(pipe, &mut lines, tell);
    }
    tell(Event::Gone);
    result
}

fn answer_one(pipe: &File, lines: &mut impl BufRead, tell: &impl Fn(Event)) -> Result<()> {
    let call = line(lines, LONGEST_CALL)?;
    let answer = match Tool::from_call(&call) {
        Ok(tool) => {
            let (sender, answer) = mpsc::channel();
            tell(Event::Call(tool, sender));
            answer
                .recv()
                .unwrap_or_else(|_| Answer::failed("The agent window was closed."))
        }
        Err(wrong) => Answer::failed(wrong),
    };
    say(pipe, &answer.to_json())
}

pub(crate) fn line(from: &mut impl BufRead, most: u64) -> Result<Value> {
    let mut text = Vec::new();
    from.take(most).read_until(b'\n', &mut text)?;
    ensure!(text.last() == Some(&b'\n'), "the other side has gone");
    Ok(serde_json::from_slice(&text)?)
}

pub(crate) fn say(mut pipe: &File, value: &Value) -> Result<()> {
    pipe.write_all(format!("{value}\n").as_bytes())?;
    Ok(())
}

/// The other end. Only the program that wrote the session down gets its secret.
pub(crate) fn open(session: &Session) -> Result<File> {
    let pipe = File::options().read(true).write(true).open(&session.pipe)?;
    let mut process = 0;
    // SAFETY: A live handle and a valid out pointer.
    unsafe { GetNamedPipeServerProcessId(handle(&pipe), &mut process) }?;
    ensure!(process == session.process, "this is not dash's window");
    Ok(pipe)
}

/// The bridge's end.
pub struct Client {
    pipe: File,
}

impl Client {
    pub fn connect(session: &Session) -> Result<Self> {
        let pipe = open(session)?;
        say(&pipe, &json!({ "secret": session.secret }))?;
        let client = Self { pipe };
        let hello = line(&mut BufReader::new(&client.pipe), 4096)?;
        ensure!(hello["ok"] == true, "the window refused");
        Ok(client)
    }

    pub fn call(&mut self, name: &str, given: &Value) -> Result<Answer> {
        say(&self.pipe, &Tool::call(name, given))?;
        let answer = line(&mut BufReader::new(&self.pipe), LONGEST_ANSWER)?;
        Answer::from_json(&answer).context("an unreadable answer")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_secret_opens_the_way() {
        let folder = std::env::temp_dir().join(format!("dash-pipe-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let session = Session::new(&folder).unwrap();
        let (sender, events) = mpsc::channel();
        serve(&session, move |event| {
            let text = match event {
                Event::Connected => "connected".into(),
                Event::Gone => "gone".into(),
                Event::Call(tool, answer) => {
                    let _ = answer.send(Answer::said("hello"));
                    format!("{tool:?}")
                }
            };
            let _ = sender.send(text);
        })
        .unwrap();

        // Someone with the name of the pipe, but not the secret.
        let mut wrong = Session::find(&folder).unwrap();
        wrong.secret = "0".repeat(64);
        assert!(Client::connect(&wrong).is_err());
        // Someone who sends no secret at all.
        let mut plain = File::options()
            .read(true)
            .write(true)
            .open(&session.pipe)
            .unwrap();
        plain.write_all(b"{\"tool\":\"screenshot\"}\n").unwrap();
        let mut rest = Vec::new();
        let _ = plain.read_to_end(&mut rest);
        assert!(rest.is_empty());
        drop(plain);
        // A pipe of another program under the same name would not get the secret.
        let mut other = Session::find(&folder).unwrap();
        other.process += 1;
        assert!(Client::connect(&other).is_err());

        let mut client = Client::connect(&Session::find(&folder).unwrap()).unwrap();
        let answer = client.call("screenshot", &Value::Null).unwrap();
        assert_eq!(answer, Answer::said("hello"));
        assert!(client.call("nonsense", &Value::Null).unwrap().failed);
        drop(client);
        let next = || events.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(
            [next(), next(), next()],
            ["connected", "Screenshot", "gone"]
        );

        session.end();
        assert!(Session::find(&folder).is_err());
        std::fs::remove_dir(&folder).unwrap();
    }
}
