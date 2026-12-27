//! What sites may use: the questions, the answers, and the page to review them.
//! dash keeps the answers itself, because the engine stops reporting that a page
//! uses a device once it has saved an answer.

use std::{
    collections::{HashMap, HashSet},
    ops::Range,
};

use engine::{Device, EngineCommand, PermissionId};
use gpui::{AnyElement, Context, Role, Window, div, prelude::*, px};
use storage::Permission;
use tabs::TabId;

use super::{BrowserEvent, BrowserWindow, library::mark, popup::Anchor};
use crate::{
    Action, address, controls, icons,
    popup::{Choice, Row},
    theme::{self, Theme},
};

/// What the user says when a site wants something.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    /// Until the tab shows another page or loads this one again.
    Once,
    Always,
    Block,
    /// Not now, but ask again next time.
    Later,
}

pub(super) struct DeviceRequest {
    tab: TabId,
    permission: PermissionId,
    origin: String,
    device: Device,
}

#[derive(Default)]
pub(super) struct Permissions {
    answers: HashMap<(String, Device), bool>,
    /// Allowed for the page that this tab shows now.
    once: HashSet<(TabId, String, Device)>,
    waiting: Vec<DeviceRequest>,
}

fn device_name(device: Device) -> &'static str {
    match device {
        Device::Camera => "camera",
        Device::Microphone => "microphone",
        Device::Location => "location",
        Device::Notifications => "notifications",
        Device::Clipboard => "clipboard",
    }
}

/// What a site wants to do with it.
fn wish(device: Device) -> &'static str {
    match device {
        Device::Camera => "use your camera",
        Device::Microphone => "use your microphone",
        Device::Location => "know where you are",
        Device::Notifications => "show notifications",
        Device::Clipboard => "read what you copied",
    }
}

/// For the list of answers.
fn title(device: Device) -> &'static str {
    match device {
        Device::Camera => "Camera",
        Device::Microphone => "Microphone",
        Device::Location => "Location",
        Device::Notifications => "Notifications",
        Device::Clipboard => "Clipboard",
    }
}

impl Permissions {
    pub fn new(saved: Vec<Permission>) -> Self {
        let answers = saved.into_iter().filter_map(|saved| {
            let device = Device::ALL
                .into_iter()
                .find(|&device| device_name(device) == saved.device)?;
            Some(((saved.origin, device), saved.allowed))
        });
        Self {
            answers: answers.collect(),
            ..Default::default()
        }
    }

    /// The question for this tab. One answer covers all devices that the same
    /// site is waiting for.
    pub fn question(&self, tab: TabId) -> Option<String> {
        let first = self.waiting.iter().find(|request| request.tab == tab)?;
        let mut names: Vec<_> = self
            .waiting
            .iter()
            .filter(|request| request.tab == tab && request.origin == first.origin)
            .map(|request| request.device)
            .collect();
        names.sort_unstable();
        names.dedup();
        let host = address::authority(&first.origin);
        let wishes = names
            .into_iter()
            .map(wish)
            .collect::<Vec<_>>()
            .join(" and ");
        let wishes = wishes.replace("camera and use your", "camera and");
        Some(format!("{host} wants to {wishes}"))
    }

    fn take(&mut self, tab: TabId) -> Vec<DeviceRequest> {
        let first = self.waiting.iter().find(|request| request.tab == tab);
        let Some(origin) = first.map(|request| request.origin.clone()) else {
            return Vec::new();
        };
        self.waiting
            .extract_if(.., |request| request.tab == tab && request.origin == origin)
            .collect()
    }

    /// Every page is gone. The answers stay.
    pub fn default_waiting(self) -> Self {
        Self {
            answers: self.answers,
            ..Default::default()
        }
    }

    /// The page is gone, and the engine has answered for it.
    pub fn forget(&mut self, tab: TabId) {
        self.waiting.retain(|request| request.tab != tab);
        self.new_document(tab);
    }

    /// "Allow once" ends here.
    pub fn new_document(&mut self, tab: TabId) {
        self.once.retain(|(allowed, ..)| *allowed != tab);
    }

    fn known(&self, tab: TabId, origin: &str, device: Device) -> Option<bool> {
        if self.once.contains(&(tab, origin.to_owned(), device)) {
            return Some(true);
        }
        self.answers.get(&(origin.to_owned(), device)).copied()
    }

    /// Saved answers for sites with this text, in the order of the page.
    pub fn list(&self, search: &str) -> Vec<(&str, Device, bool)> {
        let search = search.trim().to_lowercase();
        let answers = self.answers.iter();
        let mut list: Vec<_> = answers
            .map(|((origin, device), allowed)| (origin.as_str(), *device, *allowed))
            .filter(|(origin, ..)| origin.contains(&search))
            .collect();
        list.sort_unstable();
        list
    }
}

/// "https://a.example/" and "https://a.example" are the same site.
fn origin(uri: String) -> String {
    uri.trim_end_matches('/').to_owned()
}

impl BrowserWindow {
    pub(super) fn permission_requested(
        &mut self,
        tab: TabId,
        permission: PermissionId,
        uri: String,
        device: Device,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let origin = origin(uri);
        if let Some(allowed) = self.permissions.known(tab, &origin, device) {
            self.answer_permission(permission, allowed);
            return;
        }
        self.permissions.waiting.push(DeviceRequest {
            tab,
            permission,
            origin,
            device,
        });
        cx.emit(BrowserEvent::SiteAsks(tab));
        self.place_page(window, cx);
    }

    pub(super) fn permission_found(&mut self, uri: String, device: Device, allowed: bool) {
        self.remember_permission(origin(uri), device, allowed);
    }

    pub(super) fn answer_devices(
        &mut self,
        answer: Answer,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        for request in self.permissions.take(self.tabs.active().id) {
            let allowed = matches!(answer, Answer::Once | Answer::Always);
            self.answer_permission(request.permission, allowed);
            let DeviceRequest {
                tab,
                origin,
                device,
                ..
            } = request;
            match answer {
                Answer::Once => {
                    self.permissions.once.insert((tab, origin, device));
                }
                Answer::Always | Answer::Block => {
                    self.remember_permission(origin, device, allowed);
                }
                Answer::Later => {}
            }
        }
        self.place_page(window, cx);
        self.focus_page(window, cx);
    }

    fn answer_permission(&self, permission: PermissionId, allowed: bool) {
        let command = EngineCommand::AnswerPermission(permission, allowed);
        self.send(Action::Engine(command));
    }

    fn remember_permission(&mut self, origin: String, device: Device, allowed: bool) {
        self.store.save_permission(Permission {
            origin: origin.clone(),
            device: device_name(device).to_owned(),
            allowed,
        });
        self.permissions.answers.insert((origin, device), allowed);
    }

    // The page to review them

    fn forget_permission(&mut self, origin: String, device: Device) {
        self.store
            .forget_permission(origin.clone(), device_name(device));
        self.permissions.answers.remove(&(origin, device));
    }

    pub(super) fn ask_reset_permissions(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rows = vec![
            Row::Note("Forget what every site may use?".into()),
            Row::Separator,
            Row::new("Reset all", "Sites ask again", Choice::ResetPermissions),
            Row::new("Keep them", "", Choice::Nothing),
        ];
        let at = self.menu_place(window);
        self.show_popup(Anchor::Pointer(at), rows, None, window, cx);
    }

    pub(super) fn reset_permissions(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.store.forget_permissions();
        self.permissions.answers.clear();
        self.permissions.once.clear();
        // The engine keeps answers to its own, rarer questions.
        self.send(Action::Engine(EngineCommand::ResetPermissions));
        self.focus_tab(window, cx);
    }

    fn permission_line(&self, line: usize, cx: &Context<Self>) -> Option<(String, Device, bool)> {
        let list = self.permissions.list(self.library.search.read(cx).text());
        let &(origin, device, allowed) = list.get(line)?;
        Some((origin.to_owned(), device, allowed))
    }

    pub(super) fn change_permission_line(&mut self, line: usize, cx: &Context<Self>) {
        if let Some((origin, device, allowed)) = self.permission_line(line, cx) {
            self.remember_permission(origin, device, !allowed);
        }
    }

    pub(super) fn forget_permission_line(&mut self, line: usize, cx: &Context<Self>) {
        if let Some((origin, device, _)) = self.permission_line(line, cx) {
            self.forget_permission(origin, device);
        }
    }

    pub(super) fn permission_lines(
        &mut self,
        range: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let theme = Theme::of(window);
        let search = self.library.search.read(cx).text().to_owned();
        let list = self.permissions.list(&search).into_iter();
        let shown = list.enumerate().skip(range.start).take(range.len());
        let shown: Vec<_> = shown
            .map(|(index, (origin, device, allowed))| (index, origin.to_owned(), device, allowed))
            .collect();
        shown
            .into_iter()
            .map(|(index, origin, device, allowed)| {
                let (change, forget) = (origin.clone(), origin.clone());
                let state = if allowed { "Allowed" } else { "Blocked" };
                let spoken = format!("{}, {origin}: {state}", title(device));
                let line = div()
                    .id(("permission", index))
                    .role(Role::ListItem)
                    .aria_label(spoken)
                    .w_full()
                    .h(px(34.))
                    .flex()
                    .items_center()
                    .gap(theme::SPACE_3)
                    .px(theme::SPACE_2)
                    .rounded(theme.shape.radius)
                    .relative()
                    .child(crate::motion::surface(
                        theme.hover,
                        theme.selected,
                        theme.shape.radius,
                    ));
                mark(line, self.is_marked(index, window, cx), theme)
                    .child(div().flex_1().min_w_0().truncate().child(origin))
                    .child(div().w(px(110.)).flex_none().child(title(device)))
                    .child(
                        controls::text_button("change", state, theme)
                            .tab_stop(false)
                            .w(px(90.))
                            .text_color(if allowed { theme.text } else { theme.warning })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.remember_permission(change.clone(), device, !allowed);
                                cx.notify();
                            })),
                    )
                    .child(
                        controls::small_button(
                            "forget",
                            icons::CLOSE,
                            "Forget, and ask again",
                            theme,
                        )
                        .tab_stop(false)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.forget_permission(forget.clone(), device);
                            cx.notify();
                        })),
                    )
                    .into_any_element()
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_question_covers_a_site_but_not_another() {
        let mut permissions = Permissions::default();
        for (number, tab, origin, device) in [
            (1, 1, "https://a.example", Device::Microphone),
            (2, 1, "https://a.example", Device::Camera),
            (3, 1, "https://b.example", Device::Camera),
            (4, 2, "https://a.example", Device::Camera),
        ] {
            permissions.waiting.push(DeviceRequest {
                tab: TabId(tab),
                permission: PermissionId(number),
                origin: origin.into(),
                device,
            });
        }
        let question = permissions.question(TabId(1)).unwrap();
        assert_eq!(
            question,
            "a.example wants to use your camera and microphone"
        );
        assert_eq!(permissions.take(TabId(1)).len(), 2);
        let question = permissions.question(TabId(1)).unwrap();
        assert_eq!(question, "b.example wants to use your camera");
        let once = |tab| (TabId(tab), "https://a.example".to_owned(), Device::Camera);
        permissions.once.extend([once(1), once(2)]);
        let known = |permissions: &Permissions, tab| {
            permissions.known(TabId(tab), "https://a.example", Device::Camera)
        };
        assert_eq!(known(&permissions, 1), Some(true));
        permissions.forget(TabId(1));
        assert_eq!(known(&permissions, 1), None);
        assert_eq!(known(&permissions, 2), Some(true));
        assert_eq!(permissions.question(TabId(1)), None);
        assert!(permissions.question(TabId(2)).is_some());
    }

    #[test]
    fn saved_answers_are_used() {
        let saved = |device: &str| Permission {
            origin: origin("https://a.example/".into()),
            device: device.into(),
            allowed: true,
        };
        let permissions = Permissions::new(vec![saved("camera"), saved("something new")]);
        let key = ("https://a.example".to_owned(), Device::Camera);
        assert_eq!(permissions.answers.len(), 1);
        assert_eq!(permissions.answers.get(&key), Some(&true));
    }
}
