//! Half of dash's start is one call that loads the driver of the graphics card. The engine makes the
//! same call for itself, and two at once wait for each other. So dash's own call begins first, on
//! a thread, and the engine begins a moment later. GPUI then finds the driver ready.
//!
//! Measured on 27 December 2026, 8 starts each, first page and window in ms: before 748 and 274,
//! both at once 556 and 333, with this head start 621 and 274.

use std::{
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use gpui::BackgroundExecutor;
use windows::Win32::{
    Foundation::HMODULE,
    Graphics::{
        Direct3D::{
            D3D_DRIVER_TYPE_HARDWARE, D3D_FEATURE_LEVEL_10_1, D3D_FEATURE_LEVEL_11_0,
            D3D_FEATURE_LEVEL_11_1,
        },
        Direct3D11::{
            D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_SDK_VERSION, D3D11CreateDevice, ID3D11Device,
        },
    },
};

const HEAD_START: Duration = Duration::from_millis(120);

/// The device is not used. It keeps the driver loaded until GPUI has its own.
pub struct Driver {
    thread: Option<JoinHandle<Option<ID3D11Device>>>,
    began: Instant,
}

impl Driver {
    pub fn load() -> Self {
        let thread = thread::Builder::new().name("graphics driver".into());
        Self {
            thread: thread.spawn(create).ok(),
            began: Instant::now(),
        }
    }

    /// Waits until the driver is there, or the engine may begin anyway.
    pub fn head_start(&self) {
        let until = self.began + HEAD_START;
        let busy = || self.thread.as_ref().is_some_and(|it| !it.is_finished());
        while busy() && Instant::now() < until {
            thread::sleep(Duration::from_millis(1));
        }
    }

    /// GPUI has its own by now. Giving this one back takes a moment as well, so not while the
    /// window opens.
    pub fn give_up_later(self, executor: &BackgroundExecutor) {
        let timer = executor.timer(Duration::from_secs(3));
        let task = executor.spawn(async move {
            timer.await;
            drop(self);
        });
        task.detach();
    }
}

impl Drop for Driver {
    /// Nobody may end dash in the middle of loading a driver.
    fn drop(&mut self) {
        drop(self.thread.take().and_then(|it| it.join().ok()));
    }
}

/// What goes wrong here does so again in GPUI, which tells it.
fn create() -> Option<ID3D11Device> {
    let mut device = None;
    let levels = [
        D3D_FEATURE_LEVEL_11_1,
        D3D_FEATURE_LEVEL_11_0,
        D3D_FEATURE_LEVEL_10_1,
    ];
    // SAFETY: Valid out pointers. A device may be made on any thread.
    unsafe {
        D3D11CreateDevice(
            None,
            D3D_DRIVER_TYPE_HARDWARE,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_BGRA_SUPPORT,
            Some(&levels),
            D3D11_SDK_VERSION,
            Some(&mut device),
            None,
            None,
        )
    }
    .ok()?;
    device
}
