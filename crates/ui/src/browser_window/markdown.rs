//! Saving a page as Markdown: copied, or in a file. The `markdown` crate does the work.
//!
//! Nothing here runs until the user asks, and what the page says is only ever text.

use std::{path::PathBuf, time::Duration};

use engine::ViewCommand;
use gpui::{AppContext as _, ClipboardItem, Context, SharedString, Window};
use markdown::{Part, Source};
use tabs::{Page, TabId};

use super::{Anchor, BrowserEvent, BrowserWindow};
use crate::{popup::Row, until_free};

/// How long the notice stays.
const NOTICE: Duration = Duration::from_millis(2500);

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Wanted {
    Copy,
    /// In this file, or in one that the user picks.
    Save(Option<PathBuf>),
}

/// A page that was asked for its text.
pub(super) struct Reading {
    tab: TabId,
    selected: bool,
    wanted: Wanted,
    source: Source,
}

impl BrowserWindow {
    pub(super) fn read_page(&mut self, selected: bool, wanted: Wanted, cx: &mut Context<Self>) {
        self.hide_popup(cx);
        let tab = self.tabs.active();
        if tab.page != Page::Loaded || self.problem().is_some() {
            return;
        }
        // The address and title of now: the page may go on before it answers.
        self.reading = Some(Reading {
            tab: tab.id,
            selected,
            source: Source {
                title: tab.title.to_string(),
                url: tab.url.clone(),
            },
            wanted,
        });
        self.command_active(ViewCommand::ReadPage { selected });
    }

    pub(super) fn page_read(
        &mut self,
        tab: TabId,
        selected: bool,
        tree: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let is_it = |reading: &Reading| reading.tab == tab && reading.selected == selected;
        if !self.reading.as_ref().is_some_and(is_it) {
            return;
        }
        let Some(Reading { wanted, source, .. }) = self.reading.take() else {
            return;
        };
        let title = source.title.clone();
        let text = cx.background_spawn(async move {
            let part = if selected {
                Part::Selection
            } else {
                Part::Page
            };
            tree.and_then(|tree| markdown::convert(&tree, &source, part))
        });
        cx.spawn_in(window, async move |this, cx| {
            let text = text.await;
            until_free(cx.window_handle(), cx).await;
            let _ = this.update_in(cx, |this, window, cx| {
                cx.emit(BrowserEvent::Markdown(text.as_ref().map(String::len)));
                match (text, wanted) {
                    (None, _) if selected => {
                        this.say_done("Nothing is selected on this page.", window, cx);
                    }
                    (None, _) => this.say_done("dash found no text on this page.", window, cx),
                    (Some(text), Wanted::Save(Some(path))) => {
                        this.write_page(path, text, window, cx);
                    }
                    (Some(text), Wanted::Save(None)) => {
                        this.ask_where_to_save(&title, text, window, cx);
                    }
                    (Some(text), Wanted::Copy) => {
                        cx.write_to_clipboard(ClipboardItem::new_string(text));
                        this.say_done("Copied as clean text.", window, cx);
                    }
                }
            });
        })
        .detach();
    }

    fn ask_where_to_save(
        &mut self,
        title: &str,
        text: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let folder = std::env::var_os("USERPROFILE").unwrap_or_default();
        let folder = std::path::Path::new(&folder).join("Documents");
        let name = format!("{}.md", markdown::file_name(title));
        let chosen = cx.prompt_for_new_path(&folder, Some(&name));
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(path))) = chosen.await {
                until_free(cx.window_handle(), cx).await;
                let _ = this.update_in(cx, |this, window, cx| {
                    this.write_page(path, text, window, cx);
                });
            }
        })
        .detach();
    }

    fn write_page(
        &mut self,
        path: PathBuf,
        text: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let written = cx.background_spawn(async move { std::fs::write(path, text).is_ok() });
        cx.spawn_in(window, async move |this, cx| {
            let written = written.await;
            until_free(cx.window_handle(), cx).await;
            let _ = this.update_in(cx, |this, window, cx| {
                let words = if written {
                    "Saved as clean text."
                } else {
                    "The file could not be written."
                };
                this.say_done(words, window, cx);
            });
        })
        .detach();
    }

    /// One line below the menu button, which goes away by itself.
    pub(super) fn say_done(
        &mut self,
        words: impl Into<SharedString>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // It must not take a menu away from under the pointer. What it says is not worth
        // coming later.
        if self.popup.is_shown() {
            return;
        }
        let rows = vec![Row::Note(words.into())];
        self.show_popup(Anchor::Notice, rows, None, window, cx);
        let this_one = self.popup.lists;
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(NOTICE).await;
            until_free(cx.window_handle(), cx).await;
            let _ = this.update(cx, |this, cx| {
                // Unless something else was opened there since.
                if this.popup.lists == this_one && this.popup.is_at(Anchor::Notice) {
                    this.hide_popup(cx);
                }
            });
        })
        .detach();
    }
}
