use super::*;

/// Tabs "a", "b", ... with the first one active.
fn tabs(names: &[&str]) -> (Tabs, Vec<TabId>) {
    let mut tabs = Tabs::default();
    let blank = tabs.active().id;
    let ids: Vec<TabId> = names
        .iter()
        .map(|&name| {
            tabs.open(NewTab {
                url: name.into(),
                background: true,
                ..Default::default()
            })
            .0
        })
        .collect();
    tabs.activate(ids[0]);
    tabs.close(blank);
    (tabs, ids)
}

fn order(tabs: &Tabs) -> String {
    tabs.list().iter().map(|tab| tab.url.as_str()).collect()
}

fn child(tabs: &mut Tabs, url: &str, opener: TabId, background: bool) -> TabId {
    let new = NewTab {
        url: url.into(),
        background,
        opener: Some(opener),
        popup: None,
    };
    tabs.open(new).0
}

#[test]
fn a_blank_tab_has_no_page() {
    let mut tabs = Tabs::default();
    let (id, effects) = tabs.open(NewTab::default());
    assert!(effects.is_empty());
    assert_eq!(tabs.active().id, id);
    assert_eq!(
        tabs.navigate("x".into()),
        [
            Effect::Load {
                id,
                url: "x".into(),
                popup: None
            },
            Effect::Show(id)
        ]
    );
    assert_eq!(
        tabs.navigate("y".into()),
        [Effect::Navigate(id, "y".into())]
    );
}

#[test]
fn switching_shows_before_hiding() {
    let (mut tabs, ids) = tabs(&["a", "b"]);
    assert_eq!(
        tabs.activate(ids[1]),
        [Effect::Show(ids[1]), Effect::Hide(ids[0])]
    );
    assert!(tabs.activate(ids[1]).is_empty());
}

#[test]
fn closing_returns_to_the_tab_used_last() {
    let (mut tabs, ids) = tabs(&["a", "b", "c", "d"]);
    for id in [ids[3], ids[2], ids[1], ids[0], ids[2]] {
        tabs.activate(id);
    }
    assert_eq!(
        tabs.close(ids[2]),
        [Effect::Show(ids[0]), Effect::Close(ids[2])]
    );
    tabs.close(ids[0]);
    assert_eq!(tabs.active().id, ids[1]);
    tabs.close(ids[1]);
    assert_eq!(tabs.active().id, ids[3]);
}

#[test]
fn leaving_a_tab_never_wakes_one_and_never_shows_a_page_of_dash() {
    for sleeps in [false, true] {
        let (mut tabs, ids) = tabs(&["a"]);
        // One that was never loaded, and Settings, which was used last.
        tabs.add_unloaded(vec![SavedTab {
            url: "asleep".into(),
            ..Default::default()
        }]);
        let (own, _) = tabs.open(NewTab::default());
        tabs.set_own(own, Some("settings"));
        tabs.activate(ids[0]);
        let effects = match sleeps {
            true => tabs.sleep_now(ids[0]),
            false => tabs.close(ids[0]),
        };
        assert!(!effects.iter().any(|it| matches!(it, Effect::Load { .. })));
        let blank = tabs.active().id;
        assert!(tabs.active().is_blank());
        // The new tab that is there serves the next time, too.
        tabs.activate(own);
        let count = tabs.list().len();
        tabs.close(own);
        assert_eq!((tabs.active().id, tabs.list().len()), (blank, count - 1));
    }
}

#[test]
fn closing_a_background_tab_keeps_the_selection() {
    let (mut tabs, ids) = tabs(&["a", "b"]);
    assert_eq!(tabs.close(ids[1]), [Effect::Close(ids[1])]);
    assert_eq!(tabs.active().id, ids[0]);
}

#[test]
fn closing_a_link_tab_returns_to_where_it_was_selected() {
    let (mut tabs, ids) = tabs(&["a", "b", "c"]);
    let first = child(&mut tabs, "1", ids[0], true);
    let second = child(&mut tabs, "2", ids[0], true);
    assert_eq!(order(&tabs), "a12bc");
    tabs.activate(first);
    tabs.close(first);
    assert_eq!(tabs.active().id, ids[0]);
    tabs.activate(ids[2]);
    tabs.activate(second);
    tabs.close(second);
    assert_eq!(tabs.active().id, ids[2]);
}

#[test]
fn closing_the_last_tab_leaves_a_blank_one() {
    for pinned in [false, true] {
        let (mut tabs, ids) = tabs(&["a"]);
        tabs.set_pinned(ids[0], pinned);
        assert_eq!(tabs.close(ids[0]), [Effect::Close(ids[0])]);
        assert_eq!(tabs.list().len(), 1);
        assert_eq!(tabs.active().url, "");
        assert_eq!(tabs.active().page, Page::Unloaded);
    }
}

#[test]
fn closed_tabs_reopen_in_place_newest_first() {
    let (mut tabs, ids) = tabs(&["a", "b", "c"]);
    tabs.close(ids[1]);
    tabs.close(ids[2]);
    tabs.reopen_closed();
    assert_eq!(order(&tabs), "ac");
    tabs.reopen_closed();
    assert_eq!(order(&tabs), "abc");
    assert_eq!(tabs.active().url, "b");
    assert!(!tabs.can_reopen());
    assert!(tabs.reopen_closed().is_empty());
}

#[test]
fn blank_tabs_are_not_reopened_and_the_list_is_limited() {
    let mut tabs = Tabs::default();
    tabs.close(tabs.active().id);
    assert!(!tabs.can_reopen());
    for _ in 0..CLOSED_LIMIT + 5 {
        let (id, _) = tabs.open(NewTab {
            url: "x".into(),
            ..Default::default()
        });
        tabs.close(id);
    }
    assert_eq!(tabs.closed.len(), CLOSED_LIMIT);
}

#[test]
fn pinned_tabs_stay_first() {
    let (mut tabs, ids) = tabs(&["a", "b", "c", "d"]);
    tabs.set_pinned(ids[2], true);
    tabs.set_pinned(ids[3], true);
    assert_eq!(order(&tabs), "cdab");
    tabs.move_to(ids[0], 0);
    assert_eq!(order(&tabs), "cdab");
    tabs.move_to(ids[2], 3);
    assert_eq!(order(&tabs), "dcab");
    tabs.set_pinned(ids[3], false);
    assert_eq!(order(&tabs), "cdab");
}

#[test]
fn tabs_move_and_stop_at_the_ends() {
    let (mut tabs, ids) = tabs(&["a", "b", "c"]);
    tabs.move_active(false);
    assert_eq!(order(&tabs), "abc");
    tabs.move_active(true);
    assert_eq!(order(&tabs), "bac");
    tabs.move_to(ids[0], 99);
    assert_eq!(order(&tabs), "bca");
    assert_eq!(tabs.active().id, ids[0]);
}

#[test]
fn keyboard_selection_wraps_and_counts() {
    let (mut tabs, ids) = tabs(&["a", "b", "c"]);
    tabs.step(false);
    assert_eq!(tabs.active().id, ids[2]);
    tabs.step(true);
    assert_eq!(tabs.active().id, ids[0]);
    tabs.select_number(2);
    assert_eq!(tabs.active().id, ids[1]);
    tabs.select_number(9);
    assert_eq!(tabs.active().id, ids[2]);
    assert!(tabs.select_number(5).is_empty());
    assert!(tabs.select_number(0).is_empty());
}

#[test]
fn duplicates_sit_next_to_the_original() {
    let (mut tabs, ids) = tabs(&["a", "b"]);
    tabs.set_muted(ids[0], true);
    let effects = tabs.duplicate(ids[0]);
    assert_eq!(order(&tabs), "aab");
    let copy = tabs.active().id;
    assert_ne!(copy, ids[0]);
    assert_eq!(effects[1], Effect::SetMuted(copy, true));
}

#[test]
fn a_popup_loads_even_without_an_address() {
    let (mut tabs, ids) = tabs(&["a"]);
    let (id, effects) = tabs.open(NewTab {
        opener: Some(ids[0]),
        popup: Some(7),
        ..Default::default()
    });
    assert_eq!(
        effects[0],
        Effect::Load {
            id,
            url: String::new(),
            popup: Some(7)
        }
    );
}

#[test]
fn a_crashed_page_is_hidden_then_replaced() {
    let (mut tabs, ids) = tabs(&["a", "b"]);
    assert_eq!(tabs.page_crashed(ids[0]), [Effect::Hide(ids[0])]);
    assert!(tabs.page_crashed(ids[0]).is_empty());
    // Leaving and returning does not hide or show the dead page.
    assert_eq!(tabs.activate(ids[1]), [Effect::Show(ids[1])]);
    assert_eq!(tabs.activate(ids[0]), [Effect::Hide(ids[1])]);
    let effects = tabs.reload();
    assert_eq!(effects[0], Effect::Close(ids[0]));
    assert!(matches!(effects[1], Effect::Load { .. }));
    assert_eq!(effects[2], Effect::Show(ids[0]));
}

#[test]
fn an_engine_crash_reloads_tabs_only_when_selected() {
    let (mut tabs, ids) = tabs(&["a", "b"]);
    tabs.engine_crashed();
    assert_eq!(tabs.active().page, Page::Crashed { has_view: false });
    assert_eq!(tabs.get(ids[1]).unwrap().page, Page::Unloaded);
    assert!(matches!(tabs.reload()[0], Effect::Load { .. }));
    assert!(matches!(tabs.activate(ids[1])[0], Effect::Load { .. }));
}

#[test]
fn a_session_survives_a_restart_and_loads_one_tab() {
    let (mut tabs, ids) = tabs(&["a", "b", "c"]);
    tabs.set_pinned(ids[1], true);
    tabs.set_title(ids[2], "See".into());
    tabs.activate(ids[2]);
    let session = tabs.session();

    let mut restored = Tabs::default();
    let effects = restored.restore(session.clone());
    assert_eq!(order(&restored), "bac");
    assert_eq!(restored.active().title, "See");
    assert_eq!(restored.session(), session);
    let loads = effects
        .iter()
        .filter(|effect| matches!(effect, Effect::Load { .. }));
    assert_eq!(loads.count(), 1);
}

#[test]
fn deleted_history_leaves_no_way_back() {
    let (mut tabs, ids) = tabs(&["a", "secret", "c"]);
    let list = |urls: &[&str]| {
        let urls = urls.iter().enumerate();
        urls.map(|(key, url)| (key as i64, (*url).to_owned()))
            .collect::<Vec<_>>()
    };
    tabs.set_history(ids[0], list(&["x", "secret", "a", "secret", "y"]), 2);
    tabs.close(ids[1]);
    tabs.forget_history(|url| url == "secret");
    let saved = &tabs.session().tabs[0];
    let urls: Vec<_> = saved.history.iter().map(|entry| &*entry.url).collect();
    assert_eq!((urls, saved.position), (vec!["x", "a", "y"], 1));
    assert!(tabs.reopen_closed().is_empty());
    // The page on screen stays, even if it was deleted from the history.
    tabs.forget_history(|_| true);
    let saved = &tabs.session().tabs[0];
    assert_eq!((saved.history.len(), saved.position), (1, 0));
    assert_eq!(saved.url, "a");
}

#[test]
fn sessions_leave_out_blank_tabs() {
    let (mut tabs, _) = tabs(&["a", "b"]);
    tabs.open(NewTab::default());
    let session = tabs.session();
    assert_eq!(session.tabs.len(), 2);
    assert_eq!(session.active, 1);
    assert_eq!(Tabs::default().session(), Session::default());
    assert!(Tabs::default().restore(Session::default()).is_empty());
}

#[test]
fn pages_of_dash_itself_come_back_where_they_were() {
    let (mut before, _) = tabs(&["a", "b"]);
    let (own, _) = before.open(NewTab::default());
    before.set_own(own, Some("settings"));
    before.set_title(own, "Settings".into());
    let session = before.session();
    assert_eq!((session.tabs.len(), session.active), (3, 2));

    let mut after = Tabs::default();
    let effects = after.restore(session);
    assert!(effects.iter().all(|it| !matches!(it, Effect::Load { .. })));
    let tab = after.active();
    assert_eq!(
        (tab.own(), &*tab.url, &*tab.title),
        (Some("settings"), "", "Settings")
    );
    // A site opened there takes its place.
    after.navigate("c".into());
    assert_eq!(after.active().own(), None);
    assert_eq!(after.session().tabs[2].url, "c");
}

#[test]
fn a_tab_that_only_fetched_a_file_does_not_come_back() {
    let (mut tabs, _) = tabs(&["a", "b"]);
    let file = tabs.active().id;
    tabs.was_only_file(file);
    assert_eq!(tabs.session().tabs.len(), 1);
    // A page has arrived there after all.
    tabs.content_arrived(file);
    assert_eq!(tabs.session().tabs.len(), 2);
}

#[test]
fn a_damaged_active_index_is_harmless() {
    let mut tabs = Tabs::default();
    let saved = SavedTab {
        url: "a".into(),
        ..Default::default()
    };
    tabs.restore(Session {
        tabs: vec![saved],
        active: 99,
    });
    assert_eq!(tabs.active().url, "a");
}

#[test]
fn a_new_tab_is_kept_for_what_was_typed_in_it() {
    let draft = Draft {
        address: String::new(),
        search: "half a sen".into(),
    };
    let mut tabs = Tabs::default();
    tabs.navigate("a".into());
    tabs.open(NewTab::default());
    assert_eq!(tabs.session().tabs.len(), 1);
    tabs.set_draft(tabs.active().id, draft.clone());
    let session = tabs.session();
    assert_eq!((session.tabs.len(), session.active), (2, 1));

    let mut again = Tabs::default();
    again.restore(session);
    assert_eq!(again.active().draft(), Some(&draft));
    // A page takes its place.
    again.navigate("b".into());
    assert_eq!(again.active().draft(), None);
    assert!(again.session().tabs.iter().all(|tab| tab.draft.is_empty()));

    tabs.forget_drafts();
    assert_eq!(tabs.session().tabs.len(), 1);
}

#[test]
fn only_pinned_tabs_stay_behind_a_new_one() {
    let tab = |url: &str, pinned| SavedTab {
        url: url.into(),
        pinned,
        ..Default::default()
    };
    let mut session = Session {
        tabs: vec![tab("a", true), tab("b", false), tab("c", true)],
        active: 1,
    };
    session.keep_pinned();
    let urls: Vec<&str> = session.tabs.iter().map(|tab| tab.url.as_str()).collect();
    assert_eq!((urls, session.active), (vec!["a", "c", ""], 2));

    let mut session = Session {
        tabs: vec![tab("a", false)],
        ..Default::default()
    };
    session.keep_pinned();
    assert!(session.tabs.is_empty());
}
