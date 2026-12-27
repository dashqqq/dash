//! Whether pages are drawn by the graphics card, and the engine's own process that dash waits
//! for before it starts again.

use std::{sync::Mutex, time::Duration};

use windows::{
    Win32::{
        Foundation::{HANDLE, HMODULE},
        System::{
            ProcessStatus::{K32EnumProcessModules, K32GetModuleBaseNameW},
            Threading::{
                OpenProcess, PROCESS_QUERY_INFORMATION, PROCESS_SYNCHRONIZE, PROCESS_VM_READ,
                WaitForSingleObject,
            },
        },
    },
    core::Owned,
};

/// The engine reads its options only while no process of it runs with other ones.
static BROWSER: Mutex<Option<(u32, Handle)>> = Mutex::new(None);

struct Handle(Owned<HANDLE>);

// SAFETY: A handle of a process can be used and closed on any thread.
unsafe impl Send for Handle {}

/// Remembers the main process of the engine.
pub fn note_browser(pid: u32) {
    let Ok(mut known) = BROWSER.lock() else {
        return;
    };
    if known.as_ref().is_some_and(|(id, _)| *id == pid) {
        return;
    }
    // SAFETY: The handle is owned at once.
    let handle = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, false, pid).map(|it| Owned::new(it)) };
    *known = handle.ok().map(|handle| (pid, Handle(handle)));
}

/// Waits until the engine has ended after its last page was closed. Returns whether it has.
pub fn wait_for_end(longest: Duration) -> bool {
    let known = BROWSER.lock().ok().and_then(|mut known| known.take());
    let Some((_, handle)) = known else {
        return true;
    };
    // SAFETY: The handle is live.
    let answer = unsafe { WaitForSingleObject(*handle.0, longest.as_millis() as u32) };
    answer.0 == 0
}

/// Whether the engine's graphics process uses the graphics card. Without one, it loads a
/// renderer that calculates on the processor. `None` if that cannot be seen.
pub fn uses_card(pid: u32) -> Option<bool> {
    const MANY: usize = 512;
    let rights = PROCESS_QUERY_INFORMATION | PROCESS_VM_READ;
    // SAFETY: The handle is owned at once.
    let process = unsafe { Owned::new(OpenProcess(rights, false, pid).ok()?) };
    let mut modules = [HMODULE::default(); MANY];
    let size = size_of_val(&modules) as u32;
    let mut needed = 0;
    // SAFETY: The size is that of the list, which outlives the call.
    unsafe { K32EnumProcessModules(*process, modules.as_mut_ptr(), size, &mut needed) }
        .ok()
        .ok()?;
    let count = (needed as usize / size_of::<HMODULE>()).min(MANY);
    let names = modules[..count].iter().map(|&module| {
        let mut name = [0; 64];
        // SAFETY: The name knows its length. A module that is gone gives an empty one.
        let length = unsafe { K32GetModuleBaseNameW(*process, Some(module), &mut name) };
        String::from_utf16_lossy(&name[..length as usize])
    });
    judge(names)
}

fn judge(names: impl Iterator<Item = String>) -> Option<bool> {
    let (mut card, mut any) = (false, false);
    for name in names {
        any = true;
        match name.to_ascii_lowercase().as_str() {
            "d3d10warp.dll" | "vk_swiftshader.dll" => return Some(false),
            "d3d11.dll" | "d3d12.dll" | "vulkan-1.dll" => card = true,
            _ => {}
        }
    }
    any.then_some(card)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_renderer_on_the_processor_is_no_graphics_card() {
        let judge = |names: &[&str]| judge(names.iter().map(|&name| name.to_owned()));
        assert_eq!(
            judge(&["dxgi.dll", "d3d11.dll", "nvwgf2umx.dll"]),
            Some(true)
        );
        // As the engine is with its own switch, and after its graphics failed too often.
        assert_eq!(judge(&["d3d11.dll", "D3D10Warp.dll"]), Some(false));
        assert_eq!(judge(&["d3d11.dll", "vk_swiftshader.dll"]), Some(false));
        assert_eq!(judge(&["ntdll.dll"]), Some(false));
        assert_eq!(judge(&[]), None);
    }

    #[test]
    fn it_waits_for_the_engine_only_once() {
        assert!(wait_for_end(Duration::ZERO));
        note_browser(std::process::id());
        assert!(!wait_for_end(Duration::ZERO));
        assert!(wait_for_end(Duration::ZERO));
    }
}
