//! Every rule in the sleep table of `docs/ARCHITECTURE.md`, with a fake clock.

use super::*;

const MINUTE: u64 = 60;
const CAMERA: Capture = Capture {
    camera: true,
    microphone: false,
    screen: false,
};

/// Two tabs, "a" selected and "b" in the background, and the engine's part.
struct Bench {
    tabs: Tabs,
    a: TabId,
    b: TabId,
    seconds: u64,
    low_memory: bool,
    over_budget: bool,
    game: bool,
    never: &'static str,
    answer: Option<Check>,
    suspends: bool,
    /// Whether the page asks "Leave this page?".
    asks: Option<bool>,
    /// What the user was asked.
    asked: Option<Ask>,
    /// Everything asked of the engine so far.
    log: Vec<Effect>,
}

impl Bench {
    fn new() -> Self {
        let mut tabs = Tabs::default();
        tabs.navigate("a".into());
        let a = tabs.active().id;
        let (b, _) = tabs.open(NewTab {
            url: "b".into(),
            background: true,
            ..Default::default()
        });
        for id in [a, b] {
            tabs.load_finished(id);
        }
        Self {
            tabs,
            a,
            b,
            seconds: 0,
            low_memory: false,
            over_budget: false,
            game: false,
            never: "",
            answer: Some(Check::default()),
            suspends: true,
            asks: Some(false),
            asked: None,
            log: Vec::new(),
        }
    }

    /// Lets time pass in small steps and answers like the engine would.
    fn pass(&mut self, seconds: u64) {
        let end = self.seconds + seconds;
        while self.seconds < end {
            self.seconds += 1;
            let never = self.never;
            let never_sleeps = |url: &str| url == never;
            let rules = Rules {
                suspend_after: Some(Duration::from_secs(5 * MINUTE)),
                unload_after: Some(Duration::from_secs(30 * MINUTE)),
                low_memory: self.low_memory,
                over_budget: self.over_budget,
                game: self.game,
                never_sleeps: &never_sleeps,
            };
            let mut effects = self.tabs.tick(Duration::from_secs(self.seconds), &rules);
            while !effects.is_empty() {
                let effect = effects.remove(0);
                match effect {
                    Effect::Check(id) => {
                        effects.extend(self.tabs.checked(id, self.answer, &rules));
                    }
                    Effect::AskLeave(id) => {
                        effects.extend(self.tabs.leave_answered(id, self.asks));
                    }
                    Effect::AskSleep(_, ask) => self.asked = Some(ask),
                    Effect::Suspend(id) => self.tabs.suspend_finished(id, self.suspends),
                    _ => {}
                }
                self.log.push(effect);
            }
        }
    }

    fn b(&self) -> &Tab {
        self.tabs.get(self.b).unwrap()
    }

    fn suspended(&self) -> bool {
        self.b().page == Page::Loaded && self.b().is_asleep()
    }

    fn unloaded(&self) -> bool {
        self.b().page == Page::Unloaded
    }

    fn held(&self) -> Vec<(TabId, Held)> {
        self.tabs.held(&Rules {
            suspend_after: None,
            unload_after: None,
            low_memory: false,
            over_budget: self.over_budget,
            game: false,
            never_sleeps: &|url| url == self.never,
        })
    }

    /// More background tabs, each left ten seconds after the one before.
    fn more(&mut self, count: usize) -> Vec<TabId> {
        (0..count)
            .map(|at| {
                self.pass(10);
                let (id, _) = self.tabs.open(NewTab {
                    url: format!("more {at}"),
                    background: true,
                    ..Default::default()
                });
                self.tabs.load_finished(id);
                id
            })
            .collect()
    }

    /// Never even suspended, however long it waits.
    #[track_caller]
    fn stays_awake(&mut self) {
        self.pass(40 * MINUTE);
        assert!(!self.b().is_asleep());
        assert!(!self.log.contains(&Effect::Suspend(self.b)));
        self.low_memory = true;
        self.pass(5 * MINUTE);
        assert!(!self.b().is_asleep());
        self.low_memory = false;
        self.over_budget = true;
        self.game = true;
        self.pass(5 * MINUTE);
        assert!(!self.b().is_asleep());
    }

    /// Suspended, but never unloaded.
    #[track_caller]
    fn stays_loaded(&mut self) {
        self.pass(40 * MINUTE);
        assert!(self.suspended());
        self.low_memory = true;
        self.pass(5 * MINUTE);
        assert!(self.suspended());
        self.low_memory = false;
        self.over_budget = true;
        self.game = true;
        self.pass(5 * MINUTE);
        assert!(self.suspended());
    }
}

#[test]
fn a_page_that_would_warn_or_does_not_answer_is_never_unloaded() {
    for asks in [Some(true), None] {
        let mut bench = Bench::new();
        bench.asks = asks;
        bench.stays_loaded();
        let asked = Effect::AskLeave(bench.b);
        assert_eq!(
            bench.log.iter().filter(|&effect| *effect == asked).count(),
            1
        );
        // Looking at the tab and leaving it again starts over.
        bench.asks = Some(false);
        bench.tabs.activate(bench.b);
        bench.tabs.activate(bench.a);
        bench.pass(31 * MINUTE);
        assert!(bench.unloaded());
    }
}

#[test]
fn waking_a_tab_while_it_is_asked_keeps_its_page() {
    let mut bench = Bench::new();
    bench.pass(6 * MINUTE);
    let never_sleeps = |_: &str| false;
    let rules = Rules {
        suspend_after: Some(Duration::ZERO),
        unload_after: Some(Duration::ZERO),
        low_memory: false,
        over_budget: false,
        game: false,
        never_sleeps: &never_sleeps,
    };
    let effects = bench.tabs.tick(Duration::from_secs(7 * MINUTE), &rules);
    assert_eq!(effects, [Effect::AskLeave(bench.b)]);
    assert!(bench.suspended());
    bench.tabs.activate(bench.b);
    assert!(bench.tabs.leave_answered(bench.b, Some(false)).is_empty());
    assert_eq!(bench.b().page, Page::Loaded);
}

#[test]
fn a_quiet_tab_is_suspended_and_later_unloaded() {
    let mut bench = Bench::new();
    bench.pass(5 * MINUTE);
    assert!(!bench.b().is_asleep());
    bench.pass(2);
    assert!(bench.suspended());
    bench.pass(24 * MINUTE);
    assert!(bench.suspended());
    bench.pass(MINUTE);
    assert!(bench.unloaded());
    assert_eq!(
        bench.log,
        [
            Effect::Check(bench.b),
            Effect::Suspend(bench.b),
            Effect::AskLeave(bench.b),
            Effect::Unload(bench.b)
        ]
    );
    assert!(!bench.tabs.active().is_asleep());
}

#[test]
fn selecting_a_tab_wakes_it_and_restarts_the_clock() {
    let mut bench = Bench::new();
    bench.pass(6 * MINUTE);
    bench.tabs.activate(bench.b);
    assert!(!bench.b().is_asleep());
    bench.pass(60 * MINUTE);
    assert_eq!(bench.b().page, Page::Loaded);
    assert!(!bench.b().is_asleep());
    bench.tabs.activate(bench.a);
    bench.pass(5 * MINUTE);
    assert!(!bench.b().is_asleep());
    bench.pass(2);
    assert!(bench.b().is_asleep());
}

#[test]
fn an_unloaded_tab_loads_again_when_selected() {
    let mut bench = Bench::new();
    bench.pass(31 * MINUTE);
    let effects = bench.tabs.activate(bench.b);
    assert!(matches!(&effects[0], Effect::Load { url, .. } if url == "b"));
}

#[test]
fn audio_keeps_a_tab_awake_until_a_minute_after_it_stops() {
    let mut bench = Bench::new();
    bench.tabs.set_playing(bench.b, true);
    bench.stays_awake();
    bench.low_memory = false;
    bench.tabs.set_playing(bench.b, false);
    bench.pass(58);
    assert!(!bench.b().is_asleep());
    bench.pass(4);
    assert!(bench.b().is_asleep());
}

#[test]
fn camera_microphone_or_screen_keep_a_tab_awake_until_the_page_changes() {
    let mut bench = Bench::new();
    bench.tabs.capture_started(bench.b, CAMERA);
    bench.stays_awake();
    bench.tabs.content_arrived(bench.b);
    bench.pass(2);
    assert!(bench.b().is_asleep());
}

/// Also with the memory limit reached, little memory left, a game, and "Sleep now".
#[test]
fn nothing_puts_a_tab_with_a_camera_to_sleep_before_it_is_off() {
    let mut bench = Bench::new();
    bench.tabs.capture_started(bench.b, CAMERA);
    (bench.over_budget, bench.low_memory, bench.game) = (true, true, true);
    bench.tabs.sleep_now(bench.b);
    bench.stays_awake();
    assert_eq!(bench.tabs.sleep_question(bench.b), Some(Ask::Capture));
    bench.tabs.set_capture(bench.b, Capture::default());
    bench.pass(MINUTE);
    assert!(bench.b().is_asleep());
}

#[test]
fn an_open_call_keeps_a_tab_awake() {
    let mut bench = Bench::new();
    bench.answer = Some(Check {
        call: true,
        ..Default::default()
    });
    bench.stays_awake();
    assert_eq!(bench.tabs.sleep_question(bench.b), Some(Ask::Call));
    // It asks again now and then, and notices when the call is over.
    bench.answer = Some(Check::default());
    bench.pass(2 * MINUTE);
    assert!(bench.b().is_asleep());
}

#[test]
fn downloads_keep_a_tab_awake_until_the_last_one_ends() {
    let mut bench = Bench::new();
    bench.tabs.download_started(bench.b);
    bench.tabs.download_started(bench.b);
    bench.stays_awake();
    bench.tabs.download_ended(bench.b);
    bench.stays_awake();
    bench.tabs.download_ended(bench.b);
    bench.pass(2);
    assert!(bench.b().is_asleep());
}

#[test]
fn developer_tools_keep_a_tab_awake() {
    let mut bench = Bench::new();
    bench.tabs.devtools_opened(bench.b);
    bench.stays_awake();
    bench.tabs.devtools_all_closed();
    bench.pass(2);
    assert!(bench.b().is_asleep());
}

#[test]
fn pinned_tabs_stay_awake_and_wake_when_pinned() {
    let mut bench = Bench::new();
    bench.tabs.set_pinned(bench.b, true);
    bench.stays_awake();

    let mut bench = Bench::new();
    bench.pass(6 * MINUTE);
    bench.tabs.set_pinned(bench.b, true);
    bench.pass(1);
    assert!(!bench.b().is_asleep());
    assert_eq!(bench.log.last(), Some(&Effect::Resume(bench.b)));
}

#[test]
fn chosen_sites_stay_awake() {
    let mut bench = Bench::new();
    bench.never = "b";
    bench.stays_awake();
}

#[test]
fn unsaved_text_is_never_unloaded() {
    let mut bench = Bench::new();
    bench.answer = Some(Check {
        unsaved: true,
        ..Default::default()
    });
    bench.stays_loaded();
}

#[test]
fn a_page_that_cannot_tell_is_never_unloaded() {
    let mut bench = Bench::new();
    bench.answer = None;
    bench.stays_loaded();
}

#[test]
fn documents_are_never_unloaded() {
    let mut bench = Bench::new();
    bench.answer = Some(Check {
        pdf: true,
        ..Default::default()
    });
    bench.stays_loaded();
}

#[test]
fn linked_windows_are_never_unloaded() {
    let mut bench = Bench::new();
    bench.answer = Some(Check {
        linked: true,
        ..Default::default()
    });
    bench.stays_loaded();
}

#[test]
fn the_opener_of_a_linked_window_is_never_unloaded() {
    let mut bench = Bench::new();
    let (popup, _) = bench.tabs.open(NewTab {
        url: "p".into(),
        opener: Some(bench.b),
        popup: Some(1),
        ..Default::default()
    });
    bench.tabs.load_finished(popup);
    bench.pass(40 * MINUTE);
    assert!(bench.suspended());
    // Once the popup is known to have no link back, its opener may go.
    let rules = Rules {
        suspend_after: None,
        unload_after: None,
        low_memory: false,
        over_budget: false,
        game: false,
        never_sleeps: &|_| false,
    };
    bench.tabs.checked(popup, Some(Check::default()), &rules);
    bench.pass(1);
    assert!(bench.unloaded());
}

#[test]
fn a_refused_suspend_is_retried_and_never_leads_to_unloading() {
    let mut bench = Bench::new();
    bench.suspends = false;
    bench.low_memory = true;
    bench.pass(40 * MINUTE);
    assert_eq!(bench.b().page, Page::Loaded);
    let asked = |bench: &Bench| {
        let suspend = Effect::Suspend(bench.b);
        bench
            .log
            .iter()
            .filter(|&effect| *effect == suspend)
            .count()
    };
    assert!((35..=41).contains(&asked(&bench)), "{}", asked(&bench));
    bench.suspends = true;
    bench.pass(2 * MINUTE);
    assert!(bench.unloaded());
}

#[test]
fn a_silent_page_is_suspended_but_not_unloaded() {
    let mut bench = Bench::new();
    let rules = Rules {
        suspend_after: Some(Duration::from_secs(1)),
        unload_after: Some(Duration::from_secs(2)),
        low_memory: false,
        over_budget: false,
        game: false,
        never_sleeps: &|_| false,
    };
    let at = Duration::from_secs;
    assert!(bench.tabs.tick(at(0), &rules).is_empty());
    assert_eq!(bench.tabs.tick(at(5), &rules), [Effect::Check(bench.b)]);
    assert!(bench.tabs.tick(at(10), &rules).is_empty());
    assert_eq!(bench.tabs.tick(at(15), &rules), [Effect::Suspend(bench.b)]);
    bench.tabs.suspend_finished(bench.b, true);
    assert!(bench.tabs.tick(at(500), &rules).is_empty());
}

#[test]
fn a_tab_selected_during_the_check_stays_awake() {
    let mut bench = Bench::new();
    let rules = Rules {
        suspend_after: Some(Duration::ZERO),
        unload_after: None,
        low_memory: false,
        over_budget: false,
        game: false,
        never_sleeps: &|_| false,
    };
    assert_eq!(
        bench.tabs.tick(Duration::ZERO, &rules),
        [Effect::Check(bench.b)]
    );
    bench.tabs.activate(bench.b);
    let answer = Some(Check::default());
    assert!(bench.tabs.checked(bench.b, answer, &rules).is_empty());
    // The same for an answer about suspending.
    bench.tabs.suspend_finished(bench.b, true);
    assert!(!bench.b().is_asleep());
}

#[test]
fn audio_that_starts_during_the_check_wins() {
    let mut bench = Bench::new();
    let rules = Rules {
        suspend_after: Some(Duration::ZERO),
        unload_after: None,
        low_memory: false,
        over_budget: false,
        game: false,
        never_sleeps: &|_| false,
    };
    bench.tabs.tick(Duration::ZERO, &rules);
    bench.tabs.set_playing(bench.b, true);
    let answer = Some(Check::default());
    assert!(bench.tabs.checked(bench.b, answer, &rules).is_empty());
}

#[test]
fn low_memory_unloads_one_tab_at_a_time_oldest_first() {
    let mut bench = Bench::new();
    let (c, _) = bench.tabs.open(NewTab {
        url: "c".into(),
        ..Default::default()
    });
    bench.tabs.load_finished(c);
    bench.pass(20);
    bench.tabs.activate(bench.a);
    bench.pass(6 * MINUTE);
    assert!(bench.suspended() && bench.tabs.get(c).unwrap().is_asleep());
    bench.low_memory = true;
    bench.pass(1);
    assert!(bench.unloaded());
    assert_eq!(bench.tabs.get(c).unwrap().page, Page::Loaded);
    bench.pass(1);
    assert_eq!(bench.tabs.get(c).unwrap().page, Page::Unloaded);
}

#[test]
fn low_memory_spares_a_tab_that_was_just_used() {
    let mut bench = Bench::new();
    bench.low_memory = true;
    bench.pass(28);
    assert!(bench.log.is_empty());
    bench.pass(5);
    assert!(bench.unloaded());
}

#[test]
fn sleep_now_selects_another_tab_and_goes_as_far_as_is_safe() {
    let mut bench = Bench::new();
    bench.tabs.activate(bench.b);
    bench.tabs.sleep_now(bench.b);
    assert_eq!(bench.tabs.active().id, bench.a);
    bench.pass(2);
    assert!(bench.unloaded());

    let mut bench = Bench::new();
    bench.answer = None;
    bench.tabs.sleep_now(bench.b);
    bench.pass(5);
    assert!(bench.suspended());
}

#[test]
fn sleep_now_overrules_pins_and_ends_sound() {
    let mut bench = Bench::new();
    bench.tabs.set_pinned(bench.b, true);
    assert_eq!(bench.tabs.sleep_blocker(bench.b), None);
    bench.tabs.sleep_now(bench.b);
    bench.pass(2);
    assert!(bench.unloaded());

    let mut bench = Bench::new();
    bench.tabs.set_playing(bench.b, true);
    assert_eq!(bench.tabs.busy(bench.b), Some(KeepAwake::Audio));
    assert_eq!(bench.tabs.sleep_blocker(bench.b), None);
    bench.tabs.sleep_now(bench.b);
    bench.pass(1);
    assert!(bench.b().is_asleep());

    // The minute after the sound is only for when dash decides by itself.
    let mut bench = Bench::new();
    bench.tabs.set_playing(bench.b, true);
    bench.pass(1);
    bench.tabs.set_playing(bench.b, false);
    bench.tabs.sleep_now(bench.b);
    bench.pass(1);
    assert!(bench.b().is_asleep());
}

#[test]
fn a_page_that_downloads_sleeps_but_is_not_closed() {
    let mut bench = Bench::new();
    bench.tabs.download_started(bench.b);
    bench.tabs.sleep_now(bench.b);
    bench.pass(MINUTE);
    assert!(bench.suspended());
    bench.tabs.download_ended(bench.b);
    bench.pass(2);
    assert!(bench.unloaded());
}

#[test]
fn unsent_text_asks_and_stays() {
    let mut bench = Bench::new();
    bench.answer = Some(Check {
        unsaved: true,
        ..Default::default()
    });
    bench.tabs.sleep_now(bench.b);
    bench.pass(MINUTE);
    assert_eq!(bench.asked.take(), Some(Ask::Unsaved));
    assert!(!bench.b().is_asleep());
    bench.tabs.sleep_anyway(bench.b);
    bench.pass(60 * MINUTE);
    assert_eq!(bench.asked, None);
    assert!(bench.suspended());
}

#[test]
fn a_call_ends_only_if_the_user_agrees() {
    for camera in [true, false] {
        let mut bench = Bench::new();
        let answer = Check {
            call: !camera,
            ..Default::default()
        };
        bench.answer = Some(answer);
        // It would ask itself, but the user has just answered.
        bench.asks = Some(true);
        if camera {
            bench.tabs.capture_started(bench.b, CAMERA);
        } else {
            bench.tabs.sleep_now(bench.b);
            bench.pass(5);
            assert_eq!(bench.asked.take(), Some(Ask::Call));
        }
        assert!(bench.tabs.sleep_question(bench.b).is_some());
        assert!(!bench.b().is_asleep());
        // With text in it, it could not be closed, and the camera would stay on.
        bench.answer = Some(Check {
            unsaved: true,
            ..answer
        });
        bench.tabs.sleep_anyway(bench.b);
        bench.pass(5);
        assert_eq!(bench.asked.take(), Some(Ask::Both));
        assert!(!bench.b().is_asleep());
        bench.answer = Some(answer);
        bench.tabs.sleep_anyway(bench.b);
        bench.pass(3);
        assert_eq!(bench.asked, None);
        assert!(bench.unloaded());
    }
}

#[test]
fn sleep_now_with_nothing_else_awake_opens_a_blank_tab() {
    let mut bench = Bench::new();
    bench.pass(31 * MINUTE);
    bench.tabs.sleep_now(bench.a);
    assert_eq!(bench.tabs.active().url, "");
    assert!(bench.unloaded());
}

#[test]
fn savings_are_the_difference_and_are_kept() {
    let mut bench = Bench::new();
    assert_eq!(bench.b().saved_mb(), None);
    bench.tabs.set_memory(bench.b, 120);
    bench.pass(6 * MINUTE);
    assert_eq!(bench.b().saved_mb(), None);
    bench.tabs.set_memory(bench.b, 90);
    assert_eq!(bench.b().saved_mb(), Some(30));
    bench.pass(30 * MINUTE);
    assert_eq!(bench.b().saved_mb(), Some(120));
    let mut restored = Tabs::default();
    restored.restore(bench.tabs.session());
    assert_eq!(restored.list()[1].saved_mb(), Some(120));
}

#[test]
fn history_and_scroll_survive_unloading_and_a_restart() {
    let mut bench = Bench::new();
    let entries = || vec![(1, "b".to_owned()), (2, "c".to_owned())];
    bench.tabs.set_history(bench.b, entries(), 1);
    bench.tabs.set_url(bench.b, "c".into());
    bench.tabs.set_scroll(bench.b, "c", (0, 700));
    bench.pass(31 * MINUTE);
    assert!(bench.unloaded());

    let mut session = bench.tabs.session();
    session.active = 1;
    let mut tabs = Tabs::default();
    tabs.restore(session);
    let id = tabs.active().id;
    assert_eq!(tabs.take_scroll(id), Some((0, 700)));
    assert_eq!(tabs.take_scroll(id), None);
    assert!(tabs.can_step(false) && !tabs.can_step(true));
    assert_eq!(tabs.step_history(false), [Effect::Navigate(id, "b".into())]);
    assert_eq!(tabs.content_arrived(id), [Effect::ResetHistory(id)]);
    assert!(tabs.can_step(true));
}

#[test]
fn over_the_budget_the_tab_unused_for_longest_goes_first_and_alone() {
    let mut bench = Bench::new();
    let more = bench.more(3);
    bench.over_budget = true;
    let mut gone = Vec::new();
    for _ in 0..60 {
        bench.pass(1);
        bench
            .log
            .retain(|effect| matches!(effect, Effect::Unload(_)));
        gone.clone_from(&bench.log);
        if !gone.is_empty() {
            break;
        }
    }
    assert_eq!(gone, [Effect::Unload(bench.b)]);
    // That was enough.
    bench.over_budget = false;
    bench.pass(MINUTE);
    assert!(
        more.iter()
            .all(|&id| !bench.tabs.get(id).unwrap().is_asleep())
    );
    assert_eq!(bench.log.len(), 1);
    // And if it was not, the next one follows.
    bench.over_budget = true;
    bench.pass(20);
    let unloaded = bench
        .log
        .iter()
        .filter(|it| matches!(it, Effect::Unload(_)));
    let order: Vec<_> = unloaded.cloned().collect();
    let expected = [bench.b, more[0], more[1], more[2]].map(Effect::Unload);
    assert_eq!(order, expected);
}

#[test]
fn a_tab_that_cannot_go_does_not_stop_the_others_and_says_why() {
    let mut bench = Bench::new();
    let more = bench.more(2);
    bench.tabs.set_playing(more[0], true);
    bench.pass(MINUTE);
    bench.answer = Some(Check {
        unsaved: true,
        ..Default::default()
    });
    bench.over_budget = true;
    bench.pass(5);
    assert!(bench.suspended());
    assert_eq!(
        bench.held(),
        [
            (bench.b, Held::Unsaved),
            (more[0], Held::Awake(KeepAwake::Audio)),
            (more[1], Held::Unsaved)
        ]
    );
    // A tab that was just left is not taken away.
    let mut bench = Bench::new();
    bench.over_budget = true;
    bench.pass(20);
    assert!(!bench.b().is_asleep());
    assert_eq!(bench.held(), [(bench.b, Held::JustUsed)]);
    bench.pass(20);
    assert!(bench.unloaded());
    assert!(bench.held().is_empty());
}

#[test]
fn a_game_unloads_all_that_may_go_a_few_at_a_time() {
    let mut bench = Bench::new();
    let more = bench.more(6);
    bench.tabs.set_playing(more[2], true);
    bench.game = true;
    let never_sleeps = |_: &str| false;
    let rules = Rules {
        suspend_after: None,
        unload_after: None,
        low_memory: false,
        over_budget: false,
        game: true,
        never_sleeps: &never_sleeps,
    };
    let first = bench
        .tabs
        .clone()
        .tick(Duration::from_secs(bench.seconds + 1), &rules);
    assert_eq!(first.len(), 3);
    bench.pass(20);
    for id in more.iter().copied().chain([bench.b]) {
        let unloaded = bench.tabs.get(id).unwrap().page == Page::Unloaded;
        assert_eq!(unloaded, id != more[2]);
    }
    assert_eq!(bench.tabs.active().page, Page::Loaded);
}

#[test]
fn the_steered_tab_stays_awake_until_the_user_stops() {
    let mut it = Bench::new();
    (it.low_memory, it.over_budget, it.game) = (true, true, true);
    it.tabs.set_steered(Some(it.b));
    it.pass(90 * MINUTE);
    assert!(!it.b().is_asleep());
    assert_eq!(it.tabs.busy(it.b), Some(KeepAwake::Steered));
    // Another one is chosen: never two at a time.
    it.tabs.set_steered(Some(it.a));
    assert_eq!(it.tabs.busy(it.b), None);
    it.pass(6 * MINUTE);
    assert!(it.b().is_asleep());
}

#[test]
fn the_user_can_put_the_steered_tab_to_sleep() {
    let mut it = Bench::new();
    it.tabs.set_steered(Some(it.b));
    it.tabs.sleep_now(it.b);
    it.pass(3);
    assert!(it.b().is_asleep());
}
