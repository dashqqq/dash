//! A private window leaves nothing unfinished behind. See `storage::drop_private`.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    time::Duration,
};

use engine::{EngineCommand, FileKind};
use gpui::{AppContext, Context, Window};
use storage::{Known, Seen};

use super::{BrowserWindow, closing::Leaving};
use crate::{Action, until_free};

/// Longer than the engine takes to delete what it wrote. Then the window closes anyway, and
/// the next start of dash looks after the rest.
const END_LIMIT: Duration = Duration::from_secs(4);

/// The notes about the files of this private window that are not complete.
#[derive(Default)]
pub(super) struct Leftovers {
    /// The numbers of the notes, by the row they belong to.
    numbers: HashMap<i64, Numbers>,
}

#[derive(Default)]
struct Numbers {
    /// Of dash's own part.
    named: Option<String>,
    /// Of the file that the engine writes.
    seen: Option<String>,
}

impl Numbers {
    fn all(self) -> impl Iterator<Item = String> {
        self.named.into_iter().chain(self.seen)
    }
}

/// The folders that dash makes in the one for downloads.
pub fn folders_by_kind() -> [&'static str; 6] {
    FileKind::ALL.map(FileKind::name)
}

/// The folder for downloads that this file goes to. That it is a picture is nobody's business.
fn folder_of(path: &str) -> Option<PathBuf> {
    let folder = Path::new(path).parent()?;
    let by_kind = folder
        .file_name()
        .is_some_and(|name| folders_by_kind().iter().any(|kind| name == *kind));
    match by_kind {
        true => folder.parent().map(Path::to_owned),
        false => Some(folder.to_owned()),
    }
}

impl BrowserWindow {
    /// dash writes its own part of this file, or is about to. `then` runs once that is noted.
    pub(super) fn note_own_part(&mut self, id: i64, then: Option<Action>) {
        let number = self.downloads.get(id).and_then(|item| {
            let notes = &item.fetch.as_ref()?.notes;
            let number = Path::new(notes).file_stem()?.to_str()?.to_owned();
            Some((number, folder_of(&item.path)?))
        });
        let Some((number, folder)) = number.filter(|_| self.private) else {
            return then.into_iter().for_each(|then| self.send(then));
        };
        self.leftovers.numbers.entry(id).or_default().named = Some(number.clone());
        let (notes, actions) = (self.speeds.folder().to_owned(), self.actions.clone());
        std::thread::spawn(move || {
            if let Err(error) = storage::note_private(&notes, &number, &folder, Known::Name) {
                tracing::warn!(kind = ?error.kind(), "a private part could not be noted");
            }
            if let Some(then) = then {
                let _ = actions.unbounded_send(then);
            }
        });
    }

    /// The engine writes this file, as dash has just seen.
    pub(super) fn note_seen_part(&mut self, id: i64, seen: Seen, cx: &Context<Self>) {
        let folder = self
            .downloads
            .get(id)
            .and_then(|item| folder_of(&item.path));
        let Some(folder) = folder else { return };
        let numbers = self.leftovers.numbers.entry(id).or_default();
        let number = numbers.seen.get_or_insert_with(|| self.speeds.number());
        let (notes, number) = (self.speeds.folder().to_owned(), number.clone());
        cx.background_spawn(async move {
            let known = Known::Seen(seen);
            if let Err(error) = storage::note_private(&notes, &number, &folder, known) {
                tracing::warn!(kind = ?error.kind(), "a private part could not be noted");
            }
        })
        .detach();
    }

    /// The file is complete, and stays.
    pub(super) fn forget_part(&mut self, id: i64, cx: &Context<Self>) {
        let Some(numbers) = self.leftovers.numbers.remove(&id) else {
            return;
        };
        let notes = self.speeds.folder().to_owned();
        cx.background_spawn(async move {
            for number in numbers.all() {
                storage::forget_private(&notes, &number);
            }
        })
        .detach();
    }

    /// Before a private window closes. Returns whether there is something to wait for.
    pub(super) fn end_private_downloads(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let unfinished = self
            .downloads
            .list()
            .any(|item| item.phase.is_unfinished() || item.can_resume);
        if !self.private || (!unfinished && self.leftovers.numbers.is_empty()) {
            return false;
        }
        self.send(Action::Engine(EngineCommand::EndDownloads(self.host)));
        self.after(END_LIMIT, window, cx, |this, window, _| {
            tracing::warn!("the end of private downloads took too long");
            this.leave_now(window);
        });
        true
    }

    /// The engine has stopped all of them. What it could not delete, dash does.
    pub(super) fn downloads_ended(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !matches!(self.leaving, Leaving::Ending) {
            return;
        }
        let numbers = std::mem::take(&mut self.leftovers.numbers);
        let numbers: Vec<_> = numbers.into_values().flat_map(Numbers::all).collect();
        let notes = self.speeds.folder().to_owned();
        let gone = cx.background_spawn(async move {
            let left = storage::drop_private(&notes, &numbers, &folders_by_kind());
            if left > 0 {
                tracing::warn!(left, "private parts wait for the next start");
            }
        });
        cx.spawn_in(window, async move |this, cx| {
            gone.await;
            until_free(cx.window_handle(), cx).await;
            let _ = this.update_in(cx, |this, window, _| this.leave_now(window));
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_note_does_not_say_what_kind_of_file_it_is() {
        let folder = |path| folder_of(path).unwrap().to_string_lossy().into_owned();
        assert_eq!(folder("D:\\a\\Pictures\\b.png"), "D:\\a");
        assert_eq!(folder("D:\\a\\b.png"), "D:\\a");
        assert_eq!(folder("D:\\a\\Mine\\b.png"), "D:\\a\\Mine");
    }
}
