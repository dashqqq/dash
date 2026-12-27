//! The window that an agent such as Claude Code uses. The user opens it, watches it, and
//! answers its questions. It runs in a process and a profile of its own, and knows nothing
//! about the user's tabs, history, passwords or files.

mod company;
mod policy;
mod run;
mod view;

use std::{
    collections::{HashMap, HashSet, VecDeque},
    net::IpAddr,
    sync::mpsc::Sender,
    time::{Duration, Instant},
};

use agent::{Answer, Event};
use engine::{
    AgentAsk, AgentSays, EngineCommand, EngineEvent, Enter, Guard, Held, HoldId, HostWindow,
    LoadProblem, Preferences, ViewCommand, ViewId, ViewRect,
};
use futures::channel::{mpsc::UnboundedSender, oneshot};
use gpui::{
    Bounds, Context, FocusHandle, Pixels, ScrollHandle, SharedString, Subscription, Task, Window,
    WindowBackgroundAppearance, px,
};

use crate::{
    Action, address,
    browser_window::native_handle,
    companion::Job,
    theme::{self, Accent, Chosen, Look, Theme},
    until_free,
};
use company::Company;
use policy::{Deed, plain};

/// The settings that the agent's window gets from dash. All of them are about looks.
pub const PASSED_ON: [&str; 14] = [
    crate::browser_window::graphics::SETTING,
    "look",
    "theme",
    "accent",
    "cat",
    "companion",
    "coat-cat",
    "coat-red-panda",
    "coat-rhino",
    "coat-owl",
    "name-cat",
    "name-red-panda",
    "name-rhino",
    "name-owl",
];

/// "Allow once" can be pressed only when the question has been there for this long, so that a
/// click that was meant for something else does not answer it.
const SETTLED: Duration = Duration::from_millis(700);
/// A question that nobody answers is a no.
const PATIENCE: Duration = Duration::from_secs(180);
/// The agent has said nothing for this long, so it is probably done.
const DONE: Duration = Duration::from_secs(30);
const MOST_TABS: usize = 12;
const MOST_STEPS: usize = 200;

pub struct AgentStartup {
    pub actions: UnboundedSender<Action>,
    /// Only those in [`PASSED_ON`].
    pub settings: HashMap<String, String>,
    pub reduced_motion: bool,
    /// What to run once so that Claude Code knows dash.
    pub command: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    /// The agent may go on, if there is one.
    Running,
    Paused,
    /// The user uses the page.
    TakenOver,
    /// For good. The secret is worth nothing any more.
    Stopped,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mark {
    Now,
    Done,
    Failed,
    /// Something that the user or dash did.
    Note,
}

struct Line {
    text: SharedString,
    mark: Mark,
}

struct Tab {
    id: ViewId,
    url: String,
    title: String,
    /// The address whose content is on screen.
    arrived: String,
    loading: bool,
    /// How often a page began to load, and how often when the agent last opened one.
    loads: u64,
    loads_before: u64,
    problem: Option<Option<LoadProblem>>,
    /// Where the page wanted to send something.
    held_back: HashSet<String>,
    /// A site on the user's network that it led to, and was not allowed to.
    local: Option<String>,
}

impl Tab {
    fn new(id: ViewId, url: String) -> Self {
        Self {
            id,
            url,
            title: String::new(),
            arrived: String::new(),
            loading: true,
            loads: 0,
            loads_before: 0,
            problem: None,
            held_back: HashSet::new(),
            local: None,
        }
    }

    /// Why there is no page, if there is none.
    fn trouble(&self) -> Option<String> {
        let why = match self.problem? {
            Some(LoadProblem::Offline) => "This PC is offline.",
            Some(LoadProblem::NotFound) => "There is no such site, or it could not be looked up.",
            Some(LoadProblem::Refused) => "The server refused the connection.",
            Some(LoadProblem::Interrupted) => "The server took too long, or the connection broke.",
            Some(LoadProblem::Certificate) => {
                "The site could not prove who it is. Only the user can go on, in their own window."
            }
            Some(LoadProblem::Answer(number)) => {
                return Some(format!(
                    "The page did not load. The site answered with error {number}."
                ));
            }
            Some(LoadProblem::Circles) => {
                "The site sends from one address to the next, without end."
            }
            Some(LoadProblem::Nonsense) => "The site sent nothing that can be shown.",
            Some(LoadProblem::Blocked) => "The ad blocker stopped it.",
            Some(LoadProblem::Other) => "The engine did not say why.",
            None => return None,
        };
        Some(format!("The page did not load. {why}"))
    }
}

/// What the user is asked. Every text is short, on one line and without odd characters.
#[derive(Clone, Debug, Default, PartialEq)]
struct Question {
    deed: Deed,
    /// Host and port of the page.
    site: String,
    /// What is written on the button.
    button: String,
    /// Another site that it goes to.
    to: Option<String>,
    fields: Vec<(String, String)>,
    /// The field and the text that would go into it.
    typed: Option<(String, String)>,
    note: String,
}

impl Question {
    fn about(deed: Deed, url: &str) -> Self {
        Self {
            deed,
            site: address::authority(url).to_owned(),
            ..Self::default()
        }
    }

    fn with(mut self, note: String) -> Self {
        self.note = note;
        self
    }

    fn pressing(deed: Deed, it: &Enter) -> Self {
        let mut question = Self::about(deed, &it.url);
        question.button = plain(&it.name, 60);
        let goes = if it.submit { &it.form } else { &it.href };
        question.goes_to(goes);
        let fields = it.fields.iter();
        question.fields = fields
            .map(|(name, value)| (plain(name, 30), plain(value, 80)))
            .collect();
        question
    }

    fn typing(it: &Enter, text: &str, enter: bool) -> Self {
        const MOST: usize = 1500;
        let mut question = Self::about(Deed::Type, &it.url);
        let more = text.chars().count().saturating_sub(MOST);
        let mut shown = plain(text, MOST);
        if more > 0 {
            shown += &format!(" And {more} more letters.");
        }
        question.typed = Some((plain(&it.name, 60), shown));
        if enter {
            question.note = "Then it presses Enter, which may send it.".into();
        }
        question
    }

    fn goes_to(&mut self, url: &str) {
        let other = address::authority(url);
        if !other.is_empty() && other != self.site {
            self.to = Some(other.to_owned());
        }
    }

    /// The host and port that it names as the one that gets something.
    fn receiver(&self) -> String {
        self.to.as_ref().unwrap_or(&self.site).clone()
    }

    /// The names of sites here that hold letters of other alphabets.
    fn is_disguised(&self) -> bool {
        policy::is_disguised(&self.site) || self.to.as_deref().is_some_and(policy::is_disguised)
    }
}

enum Asker {
    /// A step of the agent waits for the answer.
    Step(oneshot::Sender<bool>),
    /// The engine holds it until then.
    Engine(HoldId),
    /// The user has pressed "Hand it back".
    HandBack,
}

struct Asked {
    question: Question,
    view: Option<ViewId>,
    asker: Asker,
    since: Instant,
    _ends: Task<()>,
}

pub struct AgentWindow {
    actions: UnboundedSender<Action>,
    host: HostWindow,
    started: Instant,
    command: SharedString,
    copied: bool,
    state: State,
    connected: bool,
    pages: Vec<Tab>,
    active: Option<ViewId>,
    next_view: u64,
    lines: VecDeque<Line>,
    scroll: ScrollHandle,
    question: Option<Asked>,
    /// Hosts whose certificate the engine has warned about.
    warned: HashSet<String>,
    /// Hosts with ports on the user's network that they have agreed to.
    local: HashSet<String>,
    /// Names that look like the internet, and where on that network they lead.
    leads: HashMap<String, IpAddr>,
    shown: policy::Shown,
    next_number: u64,
    waiting: HashMap<u64, oneshot::Sender<AgentSays>>,
    /// The tool that runs, and who waits for what it says.
    task: Option<Task<()>>,
    answer: Option<Sender<Answer>>,
    calls: u64,
    failed: bool,
    rests: Option<Task<()>>,
    company: Company,
    reduced_motion: bool,
    places: view::Places,
    focus: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl AgentWindow {
    pub fn new(startup: AgentStartup, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let AgentStartup {
            actions,
            settings,
            reduced_motion,
            command,
        } = startup;
        let setting = |name: &str| settings.get(name).map(String::as_str);
        let dark = match setting("theme") {
            Some("dark") => Some(true),
            Some("light") => Some(false),
            _ => None,
        };
        theme::choose(Chosen {
            look: setting("look")
                .and_then(Look::from_setting)
                .unwrap_or_default(),
            dark,
            accent: setting("accent")
                .and_then(Accent::from_setting)
                .unwrap_or_default(),
        });
        let subscriptions = vec![
            cx.observe_window_bounds(window, |this, window, cx| {
                this.place_page(window);
                cx.notify();
            }),
            cx.observe_window_appearance(window, |this, window, cx| {
                this.color_frame(window);
                cx.notify();
            }),
        ];
        let this = Self {
            actions,
            host: native_handle(window).unwrap_or(HostWindow(0)),
            started: Instant::now(),
            command: command.into(),
            copied: false,
            state: State::Running,
            connected: false,
            pages: Vec::new(),
            active: None,
            next_view: 1,
            lines: VecDeque::new(),
            scroll: ScrollHandle::new(),
            question: None,
            warned: HashSet::new(),
            local: HashSet::new(),
            leads: HashMap::new(),
            shown: policy::Shown::default(),
            next_number: 0,
            waiting: HashMap::new(),
            task: None,
            answer: None,
            calls: 0,
            failed: false,
            rests: None,
            company: Company::new(&settings),
            reduced_motion,
            places: view::Places::default(),
            focus: cx.focus_handle(),
            _subscriptions: subscriptions,
        };
        window.focus(&this.focus, cx);
        this.color_frame(window);
        this.send(EngineCommand::Prefer(Preferences {
            dark,
            ..Preferences::default()
        }));
        this
    }

    fn act(&self, action: Action) {
        // The receiver is gone only while the app is closing.
        let _ = self.actions.unbounded_send(action);
    }

    fn send(&self, command: EngineCommand) {
        self.act(Action::Engine(command));
    }

    fn command(&self, view: ViewId, command: ViewCommand) {
        self.send(EngineCommand::View(view, command));
    }

    fn color_frame(&self, window: &Window) {
        let theme = Theme::of(window);
        let number = |color: gpui::Rgba| u32::from(color) >> 8;
        window.set_background_appearance(WindowBackgroundAppearance::Opaque);
        self.act(Action::Frame {
            window: self.host,
            dark: theme.is_dark(),
            colors: (number(theme.chrome), number(theme.text)),
            glass: false,
        });
    }

    /// Call every two seconds.
    pub fn tick(&mut self, reduced_motion: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.send(EngineCommand::Tidy);
        if self.reduced_motion != reduced_motion {
            self.reduced_motion = reduced_motion;
            self.move_companion(window, cx);
            cx.notify();
        }
    }

    // Pages

    fn tab(&self, id: ViewId) -> Option<&Tab> {
        self.pages.iter().find(|tab| tab.id == id)
    }

    fn tab_mut(&mut self, id: ViewId) -> Option<&mut Tab> {
        self.pages.iter_mut().find(|tab| tab.id == id)
    }

    fn page_area(&self, window: &Window) -> Bounds<Pixels> {
        view::page_area(window, self.company.it.is_some())
    }

    fn page_rect(&self, window: &Window) -> ViewRect {
        let area = self.page_area(window);
        let scale = window.scale_factor();
        let at = |place: Pixels| (f32::from(place) * scale).round() as i32;
        ViewRect {
            left: at(area.left()),
            top: at(area.top()),
            right: at(area.right()).max(at(area.left())),
            bottom: at(area.bottom()).max(at(area.top())),
        }
    }

    fn place_page(&self, window: &Window) {
        if let Some(view) = self.active {
            self.command(view, ViewCommand::SetRect(self.page_rect(window)));
            self.command(view, ViewCommand::HostMoved);
        }
    }

    /// Opens this in the page that is there, or in a new tab.
    fn open_page(&mut self, url: String, new_tab: bool, window: &Window) -> ViewId {
        if let Some(view) = self.active.filter(|_| !new_tab)
            && let Some(tab) = self.tab_mut(view)
        {
            tab.loads_before = tab.loads;
            tab.loading = true;
            tab.problem = None;
            tab.local = None;
            tab.held_back.clear();
            self.command(view, ViewCommand::Navigate(url));
            return view;
        }
        self.new_tab(url, None, window)
    }

    fn new_tab(&mut self, url: String, popup: Option<engine::PopupId>, window: &Window) -> ViewId {
        if self.pages.len() >= MOST_TABS
            && let Some(oldest) = self.pages.iter().find(|tab| Some(tab.id) != self.active)
        {
            self.close(oldest.id);
        }
        let id = ViewId(self.next_view);
        self.next_view += 1;
        self.pages.push(Tab::new(id, url.clone()));
        self.send(EngineCommand::Create {
            id,
            host: self.host,
            url,
            rect: self.page_rect(window),
            visible: true,
            popup,
            private: true,
        });
        self.select(id);
        id
    }

    fn select(&mut self, id: ViewId) {
        if self.active == Some(id) {
            return;
        }
        if let Some(before) = self.active.replace(id) {
            self.command(before, ViewCommand::SetVisible(false));
        }
        self.command(id, ViewCommand::SetVisible(true));
    }

    fn close(&mut self, id: ViewId) {
        let Some(at) = self.pages.iter().position(|tab| tab.id == id) else {
            return;
        };
        self.pages.remove(at);
        self.drop_question_of(id);
        self.send(EngineCommand::Destroy(id));
        if self.active == Some(id) {
            self.active = None;
            let next = self.pages.get(at).or(self.pages.last());
            if let Some(next) = next.map(|tab| tab.id) {
                self.select(next);
            }
        }
    }

    /// What the engine says.
    pub fn handle_event(
        &mut self,
        event: EngineEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            EngineEvent::AgentSays(_, number, says) => {
                if let Some(waiting) = self.waiting.remove(&number) {
                    let _ = waiting.send(says);
                }
                return;
            }
            EngineEvent::Created(id) if self.active == Some(id) => {
                self.command(id, ViewCommand::SetRect(self.page_rect(window)));
            }
            EngineEvent::TitleChanged(id, title) => self.change(id, |tab| tab.title = title),
            EngineEvent::UrlChanged(id, url) => self.change(id, |tab| tab.url = url),
            EngineEvent::LoadStarted(id, _) => {
                self.change(id, |tab| {
                    tab.loads += 1;
                    tab.loading = true;
                    tab.problem = None;
                });
                // What was asked about is no longer there.
                self.drop_question_of(id);
            }
            EngineEvent::ContentArrived(id, url) => self.change(id, |tab| tab.arrived = url),
            EngineEvent::LoadFinished { id, ok, problem } => self.change(id, |tab| {
                tab.loading = false;
                tab.problem = (!ok).then_some(problem);
            }),
            EngineEvent::PopupRequested { popup, url, .. } => {
                let shown = plain(address::authority(&url), 60);
                self.add_line(format!("The page opened a new tab: {shown}"), Mark::Note);
                self.new_tab(url, Some(popup), window);
            }
            EngineEvent::CloseRequested(id) => self.close(id),
            EngineEvent::PageCrashed(id) | EngineEvent::CreateFailed(id, _) => {
                self.add_line("A page stopped working and was closed".into(), Mark::Failed);
                self.close(id);
            }
            EngineEvent::EngineFailed(_) => {
                self.add_line("The page engine stopped".into(), Mark::Failed);
                self.pages.clear();
                self.active = None;
                self.question = None;
            }
            EngineEvent::CertificateError(_, url) => {
                self.warned.insert(address::authority(&url).to_owned());
            }
            EngineEvent::Held {
                id,
                hold,
                what,
                url,
            } => self.engine_asks(id, hold, what, &url, window, cx),
            EngineEvent::HeldBack(id, url) => {
                let site = plain(address::authority(&url), 60);
                let is_new = self
                    .tab_mut(id)
                    .is_some_and(|tab| tab.held_back.insert(site.clone()));
                if is_new {
                    let text = format!("dash stopped the page from sending something to {site}");
                    self.add_line(text, Mark::Note);
                }
            }
            EngineEvent::LocalRefused(id, url) => {
                let site = plain(address::authority(&url), 60);
                self.change(id, |tab| tab.local = Some(url));
                let text = format!("dash stopped the page from reaching {site} on your network");
                self.add_line(text, Mark::Note);
            }
            EngineEvent::LeadsInside { site, place } => {
                if self.leads.insert(site.clone(), place) != Some(place) {
                    let site = plain(&site, 60);
                    let text = format!(
                        "dash stopped a connection: the name {site} leads to {place} on your network"
                    );
                    self.add_line(text, Mark::Note);
                }
            }
            // No camera, no place on the map, for nobody here.
            EngineEvent::PermissionRequested { permission, .. } => {
                self.send(EngineCommand::AnswerPermission(permission, false));
                let text = "dash refused the page the use of a device or a permission";
                self.add_line(text.into(), Mark::Note);
            }
            EngineEvent::DownloadStarted { path, .. } => {
                let name = path.rsplit('\\').next().unwrap_or_default();
                let text = format!("{} goes to your downloads", plain(name, 60));
                self.add_line(text, Mark::Note);
            }
            _ => return,
        }
        cx.notify();
    }

    fn change(&mut self, id: ViewId, change: impl FnOnce(&mut Tab)) {
        // Events can still arrive just after a tab closes.
        if let Some(tab) = self.tab_mut(id) {
            change(tab);
        }
    }

    // The agent

    /// What the pipe says.
    pub fn agent_event(&mut self, event: Event, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            Event::Connected => {
                self.connected = true;
                self.add_line("The agent is here".into(), Mark::Note);
            }
            Event::Gone => {
                self.connected = false;
                self.interrupt("The agent has gone.");
                self.add_line("The agent has gone".into(), Mark::Note);
                self.job_ended(!self.failed, window, cx);
            }
            Event::Call(tool, answer) => self.call(tool, answer, window, cx),
        }
        cx.notify();
    }

    /// Ends the tool that runs. The agent hears why.
    fn interrupt(&mut self, why: &str) {
        self.task = None;
        self.waiting.clear();
        self.drop_question();
        self.send(EngineCommand::Guard(Guard::Closed));
        if let Some(view) = self.active {
            self.command(view, ViewCommand::Agent(0, AgentAsk::Mark(None)));
        }
        if let Some(answer) = self.answer.take() {
            let _ = answer.send(Answer::failed(why));
            self.finish_line(true);
        }
    }

    fn tool_ended(&mut self, failed: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.answer = None;
        self.failed = failed;
        self.finish_line(failed);
        self.set_job(
            Some(if failed { Job::Worried } else { Job::Thinking }),
            window,
            cx,
        );
        let calls = self.calls;
        let timer = cx.background_executor().timer(DONE);
        self.rests = Some(cx.spawn_in(window, async move |this, cx| {
            timer.await;
            until_free(cx.window_handle(), cx).await;
            let _ = this.update_in(cx, |this, window, cx| {
                if this.calls == calls && this.task_is_over() {
                    this.job_ended(!this.failed, window, cx);
                }
            });
        }));
        cx.notify();
    }

    fn task_is_over(&self) -> bool {
        self.answer.is_none()
    }

    fn add_step(&mut self, text: String, cx: &mut Context<Self>) {
        self.finish_line(false);
        self.add_line(text, Mark::Now);
        cx.notify();
    }

    fn add_line(&mut self, text: String, mark: Mark) {
        // A note does not end the step that it belongs to.
        if self.lines.len() >= MOST_STEPS {
            self.lines.pop_front();
        }
        let text = text.into();
        self.lines.push_back(Line { text, mark });
        self.scroll.scroll_to_bottom();
    }

    fn finish_line(&mut self, failed: bool) {
        if let Some(line) = self.lines.iter_mut().rfind(|line| line.mark == Mark::Now) {
            line.mark = if failed { Mark::Failed } else { Mark::Done };
        }
    }

    // The user

    fn pause(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.state {
            State::Running => {
                self.interrupt("The user has paused the agent. Wait, and try again.");
                self.state = State::Paused;
                self.add_line("You paused the agent".into(), Mark::Note);
                self.set_job(None, window, cx);
            }
            State::TakenOver => {
                if self.question.is_none() {
                    let url = self.active.and_then(|view| self.tab(view));
                    let url = url.map_or(String::new(), |tab| tab.url.clone());
                    let question = Question::about(Deed::HandBack, &url).with(
                        "If you signed in, the agent works with your account from now on: it can \
                         read everything there, and press things in it. dash still asks you before \
                         something is sent. If you don't want that, sign out first."
                            .into(),
                    );
                    self.show_question(None, question, Asker::HandBack, window, cx);
                }
            }
            State::Paused => {
                self.state = State::Running;
                self.add_line("You let the agent go on".into(), Mark::Note);
            }
            State::Stopped => {}
        }
        cx.notify();
    }

    fn take_over(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !matches!(self.state, State::Running | State::Paused) {
            return;
        }
        self.interrupt("The user took over the page. Wait until they hand it back.");
        self.state = State::TakenOver;
        self.send(EngineCommand::Guard(Guard::Open));
        self.add_line("You took over".into(), Mark::Note);
        self.set_job(None, window, cx);
        cx.notify();
    }

    fn stop(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.state == State::Stopped {
            return;
        }
        self.interrupt("The user has stopped the agent. Do not go on.");
        self.state = State::Stopped;
        self.act(Action::EndAgentSession);
        self.add_line("You stopped the agent".into(), Mark::Note);
        self.set_job(None, window, cx);
        cx.notify();
    }

    // Questions

    /// `None` if another question is still open.
    fn ask_user(
        &mut self,
        view: Option<ViewId>,
        question: Question,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<oneshot::Receiver<bool>> {
        if self.question.is_some() {
            return None;
        }
        let (sender, answer) = oneshot::channel();
        self.show_question(view, question, Asker::Step(sender), window, cx);
        Some(answer)
    }

    fn engine_asks(
        &mut self,
        view: ViewId,
        hold: HoldId,
        what: Held,
        url: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self.tab(view).filter(|_| self.question.is_none()) else {
            self.send(EngineCommand::AnswerHold(hold, false));
            return;
        };
        let (deed, note) = match what {
            Held::Send => (Deed::Submit, String::new()),
            Held::Download(name) => (Deed::Download, format!("The file: {}", plain(&name, 100))),
        };
        let mut question = Question::about(deed, &tab.url).with(note);
        question.goes_to(url);
        self.show_question(Some(view), question, Asker::Engine(hold), window, cx);
    }

    fn show_question(
        &mut self,
        view: Option<ViewId>,
        question: Question,
        asker: Asker,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if question.deed != Deed::HandBack {
            let text = format!("Asks you: {}", question.deed.words());
            self.add_line(text, Mark::Note);
        }
        let late = cx.background_executor().timer(PATIENCE);
        let settled = cx.background_executor().timer(SETTLED);
        let ends = cx.spawn_in(window, async move |this, cx| {
            settled.await;
            until_free(cx.window_handle(), cx).await;
            let _ = this.update_in(cx, |_, _, cx| cx.notify());
            late.await;
            until_free(cx.window_handle(), cx).await;
            let _ = this.update_in(cx, |this, _, cx| {
                this.add_line("Nobody answered, so it was not done".into(), Mark::Note);
                this.drop_question();
                cx.notify();
            });
        });
        self.question = Some(Asked {
            question,
            view,
            asker,
            since: Instant::now(),
            _ends: ends,
        });
        self.set_job(Some(Job::Worried), window, cx);
        self.act(Action::Flash(self.host));
        cx.notify();
    }

    /// Only from a press of one of the two buttons.
    fn answer(&mut self, yes: bool, window: &mut Window, cx: &mut Context<Self>) {
        let is_settled = |asked: &mut Asked| !yes || asked.since.elapsed() >= SETTLED;
        let Some(asked) = self.question.take_if(is_settled) else {
            return;
        };
        let text = match (&asked.asker, yes) {
            (Asker::HandBack, true) => "You handed the page back",
            (Asker::HandBack, false) => "You kept the page",
            (_, true) => "You allowed it once",
            (_, false) => "You said no",
        };
        self.add_line(text.into(), Mark::Note);
        match asked.asker {
            Asker::Step(sender) => {
                let _ = sender.send(yes);
            }
            Asker::Engine(hold) => self.send(EngineCommand::AnswerHold(hold, yes)),
            Asker::HandBack => {
                if yes {
                    self.send(EngineCommand::Guard(Guard::Closed));
                    self.state = State::Running;
                }
                self.set_job(None, window, cx);
                cx.notify();
                return;
            }
        }
        self.set_job(Some(Job::Working), window, cx);
        cx.notify();
    }

    fn drop_question(&mut self) {
        if let Some(asked) = self.question.take()
            && let Asker::Engine(hold) = asked.asker
        {
            self.send(EngineCommand::AnswerHold(hold, false));
        }
    }

    fn drop_question_of(&mut self, view: ViewId) {
        let is_of = |asked: &Asked| asked.view == Some(view);
        if self.question.as_ref().is_some_and(is_of) {
            self.drop_question();
        }
    }

    // For tests

    pub fn describe(&self, window: &Window) -> String {
        let mut said = vec![format!("{:?}", self.state).to_lowercase()];
        if self.connected {
            said.push("connected".into());
        }
        if let Some(tab) = self.active.and_then(|view| self.tab(view)) {
            said.push(format!("page {}", tab.url));
        }
        said.push(format!("tabs {}", self.pages.len()));
        if let Some(asked) = &self.question {
            let Question {
                deed,
                site,
                button,
                to,
                ..
            } = &asked.question;
            let to = to.as_deref().unwrap_or("-");
            let last = asked.question.fields.last();
            let more = last.filter(|(name, _)| name.is_empty());
            let more = more.map_or(String::new(), |(_, more)| format!(" and {more}"));
            let disguised = if asked.question.is_disguised() {
                " disguised"
            } else {
                ""
            };
            said.push(format!(
                "question {deed:?} on {site} to {to} button {button}{more}{disguised}"
            ));
        }
        for (name, place) in self.places.all() {
            let at = place.center();
            said.push(format!(
                "{name} at {:.0} {:.0}",
                f32::from(at.x),
                f32::from(at.y)
            ));
        }
        let doing = self.company.it.as_ref().map_or("nowhere", |it| it.doing());
        said.push(format!("companion {doing}"));
        if window.is_window_active() {
            said.push("in front".into());
        }
        let last = self.lines.iter().map(|line| line.text.as_ref());
        said.push(format!("steps {}", last.collect::<Vec<_>>().join(" / ")));
        said.join(" | ")
    }

    pub fn is_stopped(&self) -> bool {
        self.state == State::Stopped
    }
}

/// Where the page may be. Also for the companion, which stands on its upper edge.
const PANEL: Pixels = px(328.);
