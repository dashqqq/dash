//! Puts background tabs into one known state once all pages have loaded, and
//! reports progress on standard output for the bench tool.

use std::{collections::HashSet, time::Duration};

use engine::{EngineCommand, EngineEvent, ViewCommand, ViewId};

use crate::{native, options::BackgroundState};

/// How long a suspended page stays asleep in `SuspendResume`.
const SLEEP: Duration = Duration::from_secs(5);

/// How long the page runs first, so that it has state to lose.
const AWAKE: Duration = Duration::from_secs(2);

pub struct Scenario {
    status: bool,
    background: Option<BackgroundState>,
    expected: usize,
    loaded: HashSet<ViewId>,
    suspending: HashSet<ViewId>,
    settled: bool,
}

/// What to do in response to an event.
#[derive(Default)]
pub struct Step {
    pub now: Vec<EngineCommand>,
    pub later: Option<(Duration, Vec<EngineCommand>)>,
}

impl Scenario {
    pub fn new(status: bool, background: Option<BackgroundState>, expected: usize) -> Self {
        Self {
            status,
            background,
            expected,
            loaded: HashSet::new(),
            suspending: HashSet::new(),
            settled: false,
        }
    }

    /// Prints one line for the bench tool. Titles come only from its own pages.
    pub fn report(&self, message: &str) {
        if self.status {
            let age = native::process_age_ms().unwrap_or_default();
            println!("dash {age} {message}");
        }
    }

    pub fn observe(&mut self, event: &EngineEvent) -> Step {
        match event {
            EngineEvent::EngineFailed(error) | EngineEvent::CreateFailed(_, error) => {
                self.report(&format!("failed {error}"));
            }
            EngineEvent::TitleChanged(id, title) => {
                self.report(&format!("title {} {title}", id.0));
            }
            // Load every page while visible, so that each state starts equal.
            EngineEvent::Created(id) if self.background.is_some() => {
                return Step {
                    now: vec![view(*id, ViewCommand::SetVisible(true))],
                    later: None,
                };
            }
            EngineEvent::ContentArrived(id, _) => self.report(&format!("arrived {}", id.0)),
            EngineEvent::DomReady(id) => self.report(&format!("ready {}", id.0)),
            EngineEvent::ClosePrompt(id) => self.report(&format!("asks {}", id.0)),
            EngineEvent::CloseRefused(id) => self.report(&format!("stays {}", id.0)),
            EngineEvent::CloseRequested(id) => self.report(&format!("closes {}", id.0)),
            EngineEvent::Checked(id, check) => {
                self.report(&format!("checked {} {check:?}", id.0));
            }
            EngineEvent::PermissionRequested { id, .. } => {
                self.report(&format!("devices {}", id.0));
            }
            EngineEvent::LoadFinished { id, ok, .. } => {
                self.report(&format!("loaded {} {ok}", id.0));
                if self.loaded.insert(*id) && self.loaded.len() == self.expected {
                    return self.all_loaded();
                }
            }
            EngineEvent::SuspendFinished { id, ok } => {
                self.report(&format!("suspended {} {ok}", id.0));
                if self.suspending.remove(id) && self.suspending.is_empty() {
                    self.settle();
                    if self.background == Some(BackgroundState::SuspendResume) {
                        let wake = view(*id, ViewCommand::SetVisible(true));
                        return Step {
                            now: Vec::new(),
                            later: Some((SLEEP, vec![wake])),
                        };
                    }
                }
            }
            _ => {}
        }
        Step::default()
    }

    fn settle(&mut self) {
        if !self.settled {
            self.settled = true;
            self.report("settled");
        }
    }

    fn all_loaded(&mut self) -> Step {
        let Some(state) = self.background else {
            self.settle();
            return Step::default();
        };
        let mut background: Vec<ViewId> = self.loaded.iter().copied().collect();
        background.sort();
        let background = background.split_off(1.min(background.len()));

        let mut now = Vec::new();
        for id in background {
            if state != BackgroundState::Awake && state != BackgroundState::Destroyed {
                now.push(view(id, ViewCommand::SetVisible(false)));
            }
            match state {
                BackgroundState::Awake | BackgroundState::Hidden => {}
                BackgroundState::HiddenLow => {
                    now.push(view(id, ViewCommand::SetLowMemory(true)));
                }
                BackgroundState::Suspended | BackgroundState::SuspendResume => {
                    self.suspending.insert(id);
                    now.push(view(id, ViewCommand::Suspend));
                }
                BackgroundState::Destroyed => now.push(EngineCommand::Destroy(id)),
            }
        }
        if self.suspending.is_empty() {
            self.settle();
        }
        if state == BackgroundState::SuspendResume {
            return Step {
                now: Vec::new(),
                later: Some((AWAKE, now)),
            };
        }
        Step { now, later: None }
    }
}

fn view(id: ViewId, command: ViewCommand) -> EngineCommand {
    EngineCommand::View(id, command)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn loaded(id: u64) -> EngineEvent {
        EngineEvent::LoadFinished {
            id: ViewId(id),
            ok: true,
            problem: None,
        }
    }

    #[test]
    fn background_tabs_are_hidden_before_suspending() {
        let mut scenario = Scenario::new(false, Some(BackgroundState::Suspended), 2);
        assert!(scenario.observe(&loaded(2)).now.is_empty());
        assert_eq!(
            scenario.observe(&loaded(1)).now,
            [
                view(ViewId(2), ViewCommand::SetVisible(false)),
                view(ViewId(2), ViewCommand::Suspend),
            ]
        );
        assert!(!scenario.settled);
        scenario.observe(&EngineEvent::SuspendFinished {
            id: ViewId(2),
            ok: true,
        });
        assert!(scenario.settled);
    }

    #[test]
    fn a_page_that_reloads_counts_once() {
        let mut scenario = Scenario::new(false, None, 2);
        scenario.observe(&loaded(1));
        scenario.observe(&loaded(1));
        assert!(!scenario.settled);
    }
}
