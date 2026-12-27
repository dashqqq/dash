//! Windows keeps a handle for every WinHTTP session that sent something. A program of its own,
//! so that no other test opens handles meanwhile.

use std::{
    io::{Read, Write},
    net::TcpListener,
    sync::atomic::AtomicBool,
    thread,
};

use netcheck::{Target, check};
use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessHandleCount};

fn handles() -> u32 {
    let mut count = 0;
    // SAFETY: The handle of this process is always there, and the pointer is valid.
    unsafe { GetProcessHandleCount(GetCurrentProcess(), &mut count) }.expect("a count");
    count
}

#[test]
fn a_check_leaves_no_handle_behind() {
    let server = TcpListener::bind("127.0.0.1:0").expect("a port");
    let url = format!("http://{}/", server.local_addr().expect("its address"));
    thread::spawn(move || {
        // The check connects once without asking anything.
        for mut visitor in server.incoming().flatten() {
            if visitor.read(&mut [0; 2048]).is_ok_and(|size| size > 0) {
                let _ = visitor.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n");
            }
        }
    });
    let target = Target::of(&url).expect("a target");
    let checks = |count| {
        for _ in 0..count {
            thread::scope(|scope| {
                scope.spawn(|| check(&target, &AtomicBool::new(false), |_| {}));
            });
        }
    };
    checks(20);
    let before = handles();
    checks(100);
    let more = handles().saturating_sub(before);
    assert!(more < 20, "{more} more handles after 100 checks");
}
