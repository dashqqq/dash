//! Puts files into folders by their kind. WebView2 waits with a download until dash has said
//! where it goes, since looking for a free name takes the disk.

use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    rc::Rc,
};

use webview2_com::Microsoft::Web::WebView2::Win32::*;
use windows::core::{HSTRING, Result};

use super::{Shared, faster::numbered};
use crate::{EngineEvent, FileKind, HostWindow, ViewId};

/// Then the number is not the trouble.
const MOST: u32 = 1000;

/// A download that waits for its place. Dropping it lets it go where it wanted to.
pub(super) struct Sorting {
    view: ViewId,
    args: ICoreWebView2DownloadStartingEventArgs,
    deferral: ICoreWebView2Deferral,
    writer: u32,
    path: PathBuf,
}

impl Drop for Sorting {
    fn drop(&mut self) {
        // SAFETY: A live object on its own thread.
        if let Err(error) = unsafe { self.deferral.Complete() } {
            tracing::warn!(%error, "a download that waited for its folder is gone");
        }
    }
}

impl Shared {
    /// Returns whether it waits now.
    pub(super) fn sort(
        &self,
        view: ViewId,
        args: &ICoreWebView2DownloadStartingEventArgs,
        path: &str,
        writer: u32,
    ) -> Result<bool> {
        let Some(kind) = FileKind::of(path) else {
            return Ok(false);
        };
        let path = PathBuf::from(path);
        let (Some(folder), Some(name)) = (path.parent(), path.file_name()) else {
            return Ok(false);
        };
        let path = folder.join(kind.name()).join(name);
        // SAFETY: Live event arguments.
        let deferral = unsafe { args.GetDeferral() }?;
        let sorting = Sorting {
            view,
            args: args.clone(),
            deferral,
            writer,
            path,
        };
        let number = {
            let mut inner = self.inner.borrow_mut();
            inner.next_number += 1;
            let number = inner.next_number;
            inner.sorting.insert(number, sorting);
            number
        };
        self.look_for_place(number);
        Ok(true)
    }

    /// Those of a private window that closes go nowhere.
    pub(super) fn drop_sorting(&self, host: HostWindow) {
        let gone: Vec<_> = {
            let mut inner = self.inner.borrow_mut();
            let of_host: Vec<u64> = inner
                .sorting
                .iter()
                .filter(|(_, it)| inner.private_host(it.view) == Some(host))
                .map(|(&number, _)| number)
                .collect();
            let gone = of_host.iter().filter_map(|it| inner.sorting.remove(it));
            gone.collect()
        };
        for sorting in gone {
            // SAFETY: The deferral keeps the arguments alive.
            if let Err(error) = unsafe { sorting.args.SetCancel(true) } {
                tracing::warn!(%error, "a private download did not end");
            }
        }
    }

    fn look_for_place(&self, number: u64) {
        let (path, taken) = {
            let inner = self.inner.borrow();
            let Some(sorting) = inner.sorting.get(&number) else {
                return;
            };
            let taken = inner.downloads.values().map(|it| lower(it.path()));
            (sorting.path.clone(), taken.collect())
        };
        let events = self.events.clone();
        let look = move || {
            let place = place(&path, &taken);
            let _ = events.unbounded_send(EngineEvent::DownloadPlaced(number, place));
        };
        let thread = std::thread::Builder::new().name("place for a download".into());
        if let Err(error) = thread.spawn(look) {
            tracing::error!(%error, "a download goes to the usual folder");
            self.inner.borrow_mut().sorting.remove(&number);
        }
    }

    /// `None` if there can be no such folder. Then it stays where it was meant to go.
    pub(super) fn place_download(self: &Rc<Self>, number: u64, place: Option<PathBuf>) {
        // Another one may have got the same name in the meantime.
        let taken = |place: &PathBuf| {
            let place = lower(&place.to_string_lossy());
            let inner = self.inner.borrow();
            inner.downloads.values().any(|it| lower(it.path()) == place)
        };
        if place.as_ref().is_some_and(taken) {
            return self.look_for_place(number);
        }
        let Some(sorting) = self.inner.borrow_mut().sorting.remove(&number) else {
            return;
        };
        let set = place.map_or(Ok(()), |place| {
            let place = HSTRING::from(place.as_os_str());
            // SAFETY: The deferral keeps the arguments alive. The string outlives the call.
            unsafe { sorting.args.SetResultFilePath(&place) }
        });
        if let Err(error) = set {
            tracing::warn!(%error, "a download goes to the usual folder");
        }
        if let Err(error) = self.download_begins(sorting.view, &sorting.args, sorting.writer) {
            tracing::warn!(%error, "a download that waited for its folder is gone");
        }
    }
}

fn lower(path: &str) -> String {
    path.to_lowercase()
}

/// The same place, or one with a number if there is such a file already.
fn place(path: &Path, taken: &HashSet<String>) -> Option<PathBuf> {
    std::fs::create_dir_all(path.parent()?).ok()?;
    (0..MOST).map(|number| numbered(path, number)).find(|it| {
        !taken.contains(&lower(&it.to_string_lossy())) && matches!(it.try_exists(), Ok(false))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_is_replaced() {
        let folder = std::env::temp_dir().join(format!("dash-sorting-{}", std::process::id()));
        let path = folder.join("Pictures").join("a.png");
        assert_eq!(place(&path, &HashSet::new()), Some(path.clone()));
        std::fs::write(&path, "mine").unwrap();
        let second = folder.join("Pictures").join("a (1).png");
        assert_eq!(place(&path, &HashSet::new()), Some(second.clone()));
        let taken = HashSet::from([lower(&second.to_string_lossy())]);
        let third = folder.join("Pictures").join("a (2).png");
        assert_eq!(place(&path, &taken), Some(third));
        // A file where the folder should be.
        std::fs::write(folder.join("Music"), "").unwrap();
        let music = folder.join("Music").join("a.mp3");
        assert_eq!(place(&music, &HashSet::new()), None);
        std::fs::remove_dir_all(folder).unwrap();
    }
}
