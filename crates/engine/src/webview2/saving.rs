//! "Save as", for a page, a link or a picture. dash asks for the place with the dialog of Windows
//! instead of the engine, because the engine tells nobody where a page went, and shows a list of its
//! own about it.
//!
//! The dialog has a thread of its own. The engine waits with the save until the answer is here.

use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant, SystemTime},
};

use webview2_com::{
    IsDefaultDownloadDialogOpenChangedEventHandler, Microsoft::Web::WebView2::Win32::*,
    SaveAsUIShowingEventHandler,
};
use windows::{
    Win32::{
        Foundation::HWND,
        System::Com::{
            CLSCTX_ALL, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
            CoUninitialize,
        },
        UI::Shell::{
            Common::COMDLG_FILTERSPEC, FOS_DONTADDTORECENT, FOS_FORCEFILESYSTEM, FileSaveDialog,
            IFileSaveDialog, IShellItem, SHCreateItemFromParsingName, SIGDN_FILESYSPATH,
        },
    },
    core::{HSTRING, Interface, PCWSTR, Result},
};

use super::{ReadyView, Shared, read_bool, read_string};
use crate::{Chosen, DownloadId, DownloadState, EngineEvent, HostWindow, ViewId, is_document};

/// A page with many pictures on a slow connection takes a while.
const SAVE_LIMIT: Duration = Duration::from_secs(600);
const LOOK: Duration = Duration::from_millis(250);

/// A save that waits for its place. Dropping it lets the engine go on.
pub(super) struct Saving {
    view: ViewId,
    args: ICoreWebView2SaveAsUIShowingEventArgs,
    deferral: ICoreWebView2Deferral,
    is_page: bool,
    url: String,
}

impl Drop for Saving {
    fn drop(&mut self) {
        // SAFETY: A live object on its own thread.
        if let Err(error) = unsafe { self.deferral.Complete() } {
            tracing::warn!(%error, "a save that waited for its place is gone");
        }
    }
}

impl Shared {
    pub(super) fn subscribe_for_saving(
        self: &std::rc::Rc<Self>,
        id: ViewId,
        view: &ReadyView,
    ) -> Result<()> {
        let mut token = 0;
        let shared = std::rc::Rc::downgrade(self);
        let asks = SaveAsUIShowingEventHandler::create(Box::new(move |_, args| {
            match (shared.upgrade(), args) {
                (Some(shared), Some(args)) => shared.ask_where(id, &args),
                _ => Ok(()),
            }
        }));
        let shared = std::rc::Rc::downgrade(self);
        let opened = IsDefaultDownloadDialogOpenChangedEventHandler::create(Box::new(
            move |core, _| match (shared.upgrade(), core) {
                (Some(shared), Some(core)) => shared.engine_list_changed(id, &core),
                _ => Ok(()),
            },
        ));
        // SAFETY: The handlers live as long as the view, and `token` is a valid out pointer.
        unsafe {
            let core = &view.core;
            core.cast::<ICoreWebView2_25>()?
                .add_SaveAsUIShowing(&asks, &mut token)?;
            core.cast::<ICoreWebView2_9>()?
                .add_IsDefaultDownloadDialogOpenChanged(&opened, &mut token)
        }
    }

    fn ask_where(&self, id: ViewId, args: &ICoreWebView2SaveAsUIShowingEventArgs) -> Result<()> {
        let (host, is_page, url) = match self.inner.borrow().views.get(&id) {
            Some(super::View::Ready(view)) if !self.options.guarded => {
                // SAFETY: `read_string` passes a valid out pointer.
                let url = read_string(|out| unsafe { view.core.Source(out) })?;
                (view.host, view.saves_page.get(), url)
            }
            // SAFETY: A plain setter on live event arguments.
            _ => return unsafe { args.SetCancel(true) },
        };
        // SAFETY: Live event arguments, and `read_string` passes a valid out pointer.
        let (name, deferral) = unsafe {
            let name = read_string(|out| args.SaveAsFilePath(out))?;
            args.SetSuppressDefaultDialog(true)?;
            (PathBuf::from(name), args.GetDeferral()?)
        };
        let saving = Saving {
            view: id,
            args: args.clone(),
            deferral,
            is_page,
            url,
        };
        let number = {
            let mut inner = self.inner.borrow_mut();
            inner.next_number += 1;
            let number = inner.next_number;
            inner.saving.insert(number, saving);
            number
        };
        let events = self.events.clone();
        let ask = move || {
            let chosen = choose(host, &name, is_page).unwrap_or_else(|error| {
                tracing::error!(%error, "nobody could be asked where to save");
                None
            });
            let _ = events.unbounded_send(EngineEvent::SaveChosen(number, chosen));
        };
        let thread = std::thread::Builder::new().name("save as".into());
        if let Err(error) = thread.spawn(ask) {
            tracing::error!(%error, "nobody can be asked where to save");
            self.finish_save(number, None);
        }
        Ok(())
    }

    /// The answer of the user. `None` saves nothing.
    pub(super) fn finish_save(&self, number: u64, chosen: Option<Chosen>) {
        let (saving, id) = {
            let mut inner = self.inner.borrow_mut();
            let Some(saving) = inner.saving.remove(&number) else {
                return;
            };
            inner.next_number += 1;
            let id = DownloadId(inner.next_number);
            if let Some(chosen) = &chosen
                && !saving.is_page
            {
                let place = chosen.path.to_string_lossy().to_lowercase();
                inner.chosen.insert(place, chosen.before.is_some());
            }
            (saving, id)
        };
        if let Err(error) = saving.answer(chosen.as_ref()) {
            tracing::warn!(%error, "the engine did not take the place for a file");
            return;
        }
        let Some(chosen) = chosen.filter(|_| saving.is_page) else {
            return;
        };
        let (view, url) = (saving.view, saving.url.clone());
        // Now the engine begins.
        drop(saving);
        let events = self.events.clone();
        let look = move || {
            let Some(size) = wait_for(&chosen) else {
                tracing::warn!("a saved page did not arrive");
                return;
            };
            let _ = events.unbounded_send(EngineEvent::DownloadStarted {
                id,
                view,
                url,
                path: chosen.path.to_string_lossy().into_owned(),
                writer: 0,
            });
            let _ = events.unbounded_send(EngineEvent::DownloadChanged {
                id,
                state: DownloadState::Done,
                received: size as i64,
                total: Some(size as i64),
            });
        };
        let thread = std::thread::Builder::new().name("saved page".into());
        if let Err(error) = thread.spawn(look) {
            tracing::error!(%error, "a saved page will not be in the list");
        }
    }

    /// Those of a private window that closes save nothing.
    pub(super) fn drop_saving(&self, host: HostWindow) {
        let numbers: Vec<u64> = {
            let inner = self.inner.borrow();
            let of_host = |it: &&u64| inner.private_host(inner.saving[it].view) == Some(host);
            inner.saving.keys().filter(of_host).copied().collect()
        };
        for number in numbers {
            self.finish_save(number, None);
        }
    }

    /// Whether the user has chosen this place for the next file.
    pub(super) fn was_chosen(&self, path: &str) -> bool {
        self.inner
            .borrow()
            .chosen
            .contains_key(&path.to_lowercase())
    }

    /// The engine's own list lies over the page. It is only for what waits there for an answer
    /// about safety, or if the user asks for it.
    fn engine_list_changed(&self, id: ViewId, core: &ICoreWebView2) -> Result<()> {
        let core = core.cast::<ICoreWebView2_9>()?;
        // SAFETY: `read_bool` passes a valid out pointer.
        let is_open = read_bool(|out| unsafe { core.IsDefaultDownloadDialogOpen(out) })?;
        const SOON: Duration = Duration::from_secs(2);
        let is_new = |it: Option<Instant>| it.is_some_and(|it| it.elapsed() < SOON);
        let comes_back = !is_open && is_new(self.inner.borrow().list_wanted.take());
        if comes_back {
            // SAFETY: A live object on its own thread.
            return unsafe { core.OpenDefaultDownloadDialog() };
        }
        let (has_keys, is_wanted) = {
            let inner = self.inner.borrow();
            let asked = inner.list_asked.get();
            inner.list_asked.set(asked && is_open);
            // Closing and opening again is reported late, and more than once.
            let has_keys = is_new(inner.list_has_keys.get());
            let held = inner.downloads.values().any(|it| it.is_held(id));
            (has_keys, asked || held)
        };
        if is_open && is_wanted && !has_keys {
            let _ = self.events.unbounded_send(EngineEvent::WarningCame(id));
        }
        if !is_open || is_wanted {
            return Ok(());
        }
        // SAFETY: A live object on its own thread.
        unsafe { core.CloseDefaultDownloadDialog() }
    }
}

impl Saving {
    fn answer(&self, chosen: Option<&Chosen>) -> Result<()> {
        // SAFETY: The deferral keeps the arguments alive. The string outlives the call.
        unsafe {
            let Some(chosen) = chosen else {
                return self.args.SetCancel(true);
            };
            self.args
                .SetSaveAsFilePath(&HSTRING::from(chosen.path.as_os_str()))?;
            // The dialog has asked about it.
            self.args.SetAllowReplace(true)?;
            if self.is_page {
                self.args.SetKind(match chosen.kind {
                    1 => COREWEBVIEW2_SAVE_AS_KIND_HTML_ONLY,
                    2 => COREWEBVIEW2_SAVE_AS_KIND_SINGLE_FILE,
                    _ => COREWEBVIEW2_SAVE_AS_KIND_COMPLETE,
                })?;
            }
            Ok(())
        }
    }
}

/// Files that a browser only shows, although they are not in the list of documents. The engine
/// does not hold them after the user has chosen where they go.
pub(super) fn is_shown(path: &str) -> bool {
    let kind = Path::new(path).extension().unwrap_or_default();
    let kind = kind.to_string_lossy().to_ascii_lowercase();
    is_document(path) || matches!(kind.as_str(), "htm" | "html" | "xhtml" | "svg" | "css")
}

/// The size of the file once the engine has written it.
fn wait_for(chosen: &Chosen) -> Option<u64> {
    let end = Instant::now() + SAVE_LIMIT;
    let mut before = None;
    while Instant::now() < end {
        std::thread::sleep(LOOK);
        let Ok(now) = std::fs::metadata(&chosen.path) else {
            continue;
        };
        let state = (now.modified().ok(), now.len());
        if state.0 != chosen.before && state.1 > 0 && before == Some(state) {
            return Some(state.1);
        }
        before = Some(state);
    }
    None
}

/// Shows the dialog of Windows and waits for it. Not on the UI thread.
fn choose(host: HostWindow, name: &Path, is_page: bool) -> Result<Option<Chosen>> {
    struct Com;
    impl Drop for Com {
        fn drop(&mut self) {
            // SAFETY: Belongs to the successful `CoInitializeEx` of this thread.
            unsafe { CoUninitialize() };
        }
    }
    // SAFETY: This thread is new and has not used COM before.
    unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.ok()?;
    let _com = Com;

    let types = types(name, is_page);
    let filters: Vec<_> = types
        .iter()
        .map(|(name, spec)| COMDLG_FILTERSPEC {
            pszName: PCWSTR(name.as_ptr()),
            pszSpec: PCWSTR(spec.as_ptr()),
        })
        .collect();
    let ending = name.extension().map(HSTRING::from);
    // SAFETY: Live objects on this thread. All strings outlive their calls, and Windows copies
    // what it keeps.
    unsafe {
        let dialog: IFileSaveDialog = CoCreateInstance(&FileSaveDialog, None, CLSCTX_ALL)?;
        dialog.SetOptions(dialog.GetOptions()? | FOS_FORCEFILESYSTEM | FOS_DONTADDTORECENT)?;
        dialog.SetFileTypes(&filters)?;
        if let Some(ending) = &ending {
            dialog.SetDefaultExtension(ending)?;
        }
        if let Some(name) = name.file_name() {
            dialog.SetFileName(&HSTRING::from(name))?;
        }
        if let Some(folder) = name.parent()
            && let Ok(folder) =
                SHCreateItemFromParsingName::<_, _, IShellItem>(&HSTRING::from(folder), None)
        {
            dialog.SetFolder(&folder)?;
        }
        // It fails if the user cancels, and if the window has gone.
        if dialog.Show(Some(HWND(host.0 as _))).is_err() {
            return Ok(None);
        }
        let place = dialog.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
        let path = PathBuf::from(place.to_string().unwrap_or_default());
        CoTaskMemFree(Some(place.0.cast()));
        let kind = dialog.GetFileTypeIndex()?.saturating_sub(1);
        Ok(Some(chosen(path, kind, is_page)))
    }
}

fn chosen(path: PathBuf, kind: u32, is_page: bool) -> Chosen {
    let ending = path.extension().unwrap_or_default().to_ascii_lowercase();
    let is_one_file = ending == "mhtml" || ending == "mht";
    let kind = match (is_page, is_one_file) {
        // The name counts more than the list below it.
        (true, true) => 2,
        (true, false) if kind == 2 => 0,
        (true, false) => kind,
        (false, _) => 0,
    };
    let modified = |it: std::fs::Metadata| it.modified().unwrap_or(SystemTime::UNIX_EPOCH);
    let before = std::fs::metadata(&path).ok().map(modified);
    Chosen { path, kind, before }
}

/// What the dialog offers: names and endings.
fn types(name: &Path, is_page: bool) -> Vec<(HSTRING, HSTRING)> {
    let pair = |name: &str, spec: &str| (HSTRING::from(name), HSTRING::from(spec));
    if is_page {
        return vec![
            pair("Web page, complete (*.html, *.htm)", "*.html;*.htm"),
            pair("Web page, only the text (*.html, *.htm)", "*.html;*.htm"),
            pair("Web page in a single file (*.mhtml)", "*.mhtml"),
        ];
    }
    let all = pair("All files (*.*)", "*.*");
    let ending = name.extension().map(|it| it.to_string_lossy().into_owned());
    match ending.filter(|it| it.chars().all(char::is_alphanumeric)) {
        Some(ending) => {
            let text = format!("{} file (*.{ending})", ending.to_uppercase());
            vec![pair(&text, &format!("*.{ending}")), all]
        }
        None => vec![all],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_name_of_a_page_decides_how_it_is_saved() {
        let kind = |name: &str, picked, is_page| chosen(name.into(), picked, is_page).kind;
        assert_eq!(kind("nowhere\\a.html", 0, true), 0);
        assert_eq!(kind("nowhere\\a.html", 1, true), 1);
        assert_eq!(kind("nowhere\\a.MHTML", 0, true), 2);
        // Otherwise a file with the name of a page would hold something else.
        assert_eq!(kind("nowhere\\a.html", 2, true), 0);
        assert_eq!(kind("nowhere\\a.mhtml", 1, false), 0);
    }

    #[test]
    fn a_program_is_still_held() {
        for name in ["a.pdf", "a.html", "a.SVG", "a.png"] {
            assert!(is_shown(name), "{name}");
        }
        for name in ["a.exe", "a.js", "a.hta", "a.html.exe", "a.mhtml", "a"] {
            assert!(!is_shown(name), "{name}");
        }
    }

    #[test]
    fn a_dialog_offers_the_kind_of_the_file() {
        let names = |name: &str| {
            let types = types(Path::new(name), false);
            let specs = types.into_iter().map(|(_, spec)| spec.to_string());
            specs.collect::<Vec<_>>()
        };
        assert_eq!(names("C:\\x\\a.pdf"), ["*.pdf", "*.*"]);
        assert_eq!(names("C:\\x\\a"), ["*.*"]);
        assert_eq!(names("C:\\x\\a.b;c"), ["*.*"]);
    }
}
