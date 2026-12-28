//! The engine's first process begins with the first page area, and that needs a window. dash's own
//! window takes a quarter of a second. So the first area is made beside it, in a window that is
//! never shown, and moves into the real one as soon as that is there.

use std::{
    rc::Rc,
    time::{Duration, Instant},
};

use windows::{
    Win32::{
        Foundation::{E_POINTER, HWND},
        System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx},
        UI::WindowsAndMessaging::{
            CreateWindowExW, DestroyWindow, DispatchMessageW, MSG, MWMO_INPUTAVAILABLE,
            MsgWaitForMultipleObjectsEx, PM_REMOVE, PeekMessageW, QS_ALLINPUT, WS_EX_NOACTIVATE,
            WS_EX_TOOLWINDOW, WS_POPUP,
        },
    },
    core::{Result, w},
};

use super::*;

/// Usually a few milliseconds. The window must not wait longer than this for the engine.
const PATIENCE: Duration = Duration::from_millis(100);

/// The window that is never shown.
pub(super) struct Shelter(HWND);

impl Shelter {
    fn new() -> Result<Self> {
        // SAFETY: A plain window of Windows' own class, without text or owner. It is destroyed on
        // this thread, like everything here.
        let window = unsafe {
            CreateWindowExW(
                WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                w!("STATIC"),
                None,
                WS_POPUP,
                0,
                0,
                1,
                1,
                None,
                None,
                None,
                None,
            )
        }?;
        Ok(Self(window))
    }
}

impl Drop for Shelter {
    fn drop(&mut self) {
        // SAFETY: The window belongs to this one.
        let _ = unsafe { DestroyWindow(self.0) };
    }
}

#[derive(Default)]
pub(super) enum Warm {
    #[default]
    Not,
    /// The engine makes it.
    Coming(Shelter),
    /// This view gets it as soon as it is there.
    Promised(Shelter, ViewId),
    Waiting(Shelter, ICoreWebView2Controller),
}

impl Shared {
    /// Whatever goes wrong here is tried again, and told, with the first page.
    pub(super) fn warm_up(self: &Rc<Self>) {
        if let Err(error) = self.start_warm() {
            tracing::warn!(%error, "the engine starts with the first page instead");
            let mut inner = self.inner.borrow_mut();
            if matches!(inner.environment, Environment::Starting) {
                inner.environment = Environment::NotStarted;
            }
        }
    }

    fn start_warm(self: &Rc<Self>) -> Result<()> {
        // SAFETY: This thread stays an apartment of its own until dash ends, which GPUI wants
        // as well.
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.ok()?;
        self.inner.borrow_mut().environment = Environment::Starting;
        self.create_environment()?;
        let end = Instant::now() + PATIENCE;
        let environment = loop {
            match &self.inner.borrow().environment {
                Environment::Ready(environment) => break environment.clone(),
                // `create_environment` has told why.
                Environment::NotStarted => return Ok(()),
                Environment::Starting => {}
            }
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() {
                // It comes later, and then without this.
                return Ok(());
            }
            let mut message = MSG::default();
            // SAFETY: Ordinary handling of messages on this thread. dash has no window yet, so
            // these are the engine's own.
            unsafe {
                MsgWaitForMultipleObjectsEx(
                    None,
                    left.as_millis() as u32 + 1,
                    QS_ALLINPUT,
                    MWMO_INPUTAVAILABLE,
                );
                while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
                    DispatchMessageW(&message);
                }
            }
        };
        let shelter = Shelter::new()?;
        let window = shelter.0;
        self.inner.borrow_mut().warm = Warm::Coming(shelter);
        let shared = self.clone();
        let made =
            CreateCoreWebView2ControllerCompletedHandler::create(Box::new(move |result, made| {
                let made = result.and_then(|()| made.ok_or_else(|| E_POINTER.into()));
                shared.warm_ready(made);
                Ok(())
            }));
        // SAFETY: On the thread of the environment, with a live window.
        let asked = unsafe { environment.CreateCoreWebView2Controller(window, &made) };
        if asked.is_err() {
            self.inner.borrow_mut().warm = Warm::Not;
        }
        asked
    }

    fn warm_ready(self: &Rc<Self>, made: Result<ICoreWebView2Controller>) {
        let warm = std::mem::take(&mut self.inner.borrow_mut().warm);
        match (warm, made) {
            (Warm::Coming(shelter), Ok(controller)) => {
                self.inner.borrow_mut().warm = Warm::Waiting(shelter, controller);
            }
            (Warm::Promised(shelter, id), Ok(controller)) => self.move_in(shelter, controller, id),
            // The usual way, which also tells what is wrong.
            (Warm::Promised(_, id), Err(_)) => self.start_view(id),
            (_, Err(error)) => tracing::warn!(%error, "no page area before the window"),
            // The engine was started again meanwhile.
            (_, Ok(controller)) => close(&controller),
        }
    }

    /// Whether this view gets the one that was made before the window.
    pub(super) fn takes_warm(self: &Rc<Self>, id: ViewId) -> bool {
        let warm = std::mem::take(&mut self.inner.borrow_mut().warm);
        match warm {
            Warm::Coming(shelter) => {
                self.inner.borrow_mut().warm = Warm::Promised(shelter, id);
                true
            }
            Warm::Waiting(shelter, controller) => {
                self.move_in(shelter, controller, id);
                true
            }
            other => {
                self.inner.borrow_mut().warm = other;
                false
            }
        }
    }

    fn move_in(self: &Rc<Self>, shelter: Shelter, controller: ICoreWebView2Controller, id: ViewId) {
        let host = match self.inner.borrow().views.get(&id) {
            Some(View::Creating { host, .. }) => HWND(host.0 as _),
            // The page was closed before it began. The next one may have it.
            _ => {
                self.inner.borrow_mut().warm = Warm::Waiting(shelter, controller);
                return;
            }
        };
        // SAFETY: Both windows live on this thread.
        if let Err(error) = unsafe { controller.SetParentWindow(host) } {
            tracing::warn!(%error, "the first page area could not move");
            close(&controller);
            self.start_view(id);
            return;
        }
        drop(shelter);
        if let Err(error) = self.controller_ready(id, controller) {
            self.inner.borrow_mut().views.remove(&id);
            self.send(EngineEvent::CreateFailed(id, error.message()));
        }
    }
}
