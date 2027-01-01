//! "Give to Bo": a few steps that the user selected on a page, one at a time on a piece of paper
//! that the companion holds. They are plain text, belong to this window only and are written
//! nowhere: not to the disk, not to the log, and no page is asked for them again.

use std::rc::Rc;

use gpui::{
    AnyElement, Context, Div, ElementId, IntoElement, Pixels, Role, SharedString, Stateful, Window,
    div, prelude::*, px,
};
use unicode_segmentation::UnicodeSegmentation;

use super::{BrowserWindow, geometry::Layout, popup::Anchor};
use crate::{
    companion::News,
    controls::{icon, icon_button, main_button, quiet_button, small_button},
    icons,
    popup::{Choice, Row},
    theme::{self, Theme},
};

const MOST: usize = 30;
const LONGEST: usize = 500;
/// In a lower window the paper would leave too little of the tabs.
const LOWEST: Pixels = px(480.);
/// A longer step can be opened, because the paper may not show all of it.
const LONG: usize = 160;
const FORGETS: &str = "Only in this window. Close it or choose Clear to forget these steps.";

#[derive(Debug, PartialEq)]
pub(super) struct Guide {
    steps: Vec<SharedString>,
    /// As many as there are steps: all done.
    at: usize,
    folded: bool,
    /// Whether to say how long it stays. Only until the first step is done.
    explains: bool,
    /// The user wanted to close the window, was asked about these steps and stayed.
    asked: bool,
}

/// What the user does with it, in the menus.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GuideStep {
    Done,
    Back,
    Again,
    Clear,
    /// Instead of the ones that are not finished.
    Replace(Rc<Vec<SharedString>>),
    /// The companion goes, and the steps with it.
    SendHome,
}

/// Why the selected text is no list of steps.
#[derive(Debug, PartialEq)]
enum Unfit {
    Empty,
    TooMany,
    TooLong,
}

impl Unfit {
    fn words(&self) -> &'static str {
        match self {
            Self::Empty => "There is no text in the selection.",
            Self::TooMany => "Too much at once. Select up to 30 steps.",
            Self::TooLong => "One of these steps is too long. Each can have up to 500 characters.",
        }
    }
}

/// Letters that nobody sees and that change how others are read. The joiner stays: it holds
/// some letters and pictures together.
fn is_hidden(it: char) -> bool {
    it.is_control()
        || matches!(it, '\u{200b}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}'
            | '\u{2060}'..='\u{2069}' | '\u{feff}' | '\u{fffc}')
}

/// "Step 3" or "3." alone, as some pages have it above the step itself.
fn is_number(line: &str) -> bool {
    let word = line.get(..4).filter(|it| it.eq_ignore_ascii_case("step"));
    let rest = word.map_or(line, |_| line[4..].trim_start());
    let digits = rest.trim_end_matches(['.', ')', ':']);
    (1..=2).contains(&digits.len()) && digits.bytes().all(|it| it.is_ascii_digit())
}

/// What a page calls a box beside its steps. In other languages the box stays a step.
const BOXES: [&str; 10] = [
    "warning",
    "caution",
    "danger",
    "attention",
    "important",
    "note",
    "notice",
    "tip",
    "hint",
    "info",
];

/// "WARNING", "Note:" or "TIP Take two" at the beginning of a line: the word, and what follows it.
/// "Note the number" is a step.
fn box_of(line: &str) -> Option<(&str, &str)> {
    let end = line
        .find(|it: char| !it.is_alphabetic())
        .unwrap_or(line.len());
    let (word, rest) = line.split_at(end);
    if !BOXES.iter().any(|it| word.eq_ignore_ascii_case(it)) {
        return None;
    }
    let text = rest.trim_start_matches([':', '!', ' ']);
    let is_loud = word.len() > 1 && word.chars().all(char::is_uppercase);
    let is_marked = text.is_empty() || rest.starts_with([':', '!']);
    (is_marked || is_loud && rest.starts_with(' ')).then_some((word, text))
}

/// Puts a box behind the step that it belongs to. Without one, or if both together are too long,
/// it stays alone, so that no word is lost.
fn add_box(steps: &mut Vec<String>, text: String) {
    if let Some(step) = steps.last_mut()
        && step.graphemes(true).count() + 1 + text.graphemes(true).count() <= LONGEST
    {
        step.push(' ');
        step.push_str(&text);
    } else {
        steps.push(text);
    }
}

/// One step for each line of the text. Nothing is shortened: too much is no list.
fn steps_of(selected: &str) -> Result<Vec<SharedString>, Unfit> {
    let ends = |it: char| {
        matches!(
            it,
            '\n' | '\r' | '\u{b}' | '\u{c}' | '\u{85}' | '\u{2028}' | '\u{2029}'
        )
    };
    let mut steps: Vec<String> = Vec::new();
    let mut number: Option<String> = None;
    // The name of a box, whose text comes in the next line.
    let mut named: Option<String> = None;
    for line in selected.split(ends) {
        let line = line
            .split_whitespace()
            .map(|word| word.replace(is_hidden, ""));
        let line = line
            .filter(|word| !word.is_empty())
            .collect::<Vec<_>>()
            .join(" ");
        if line.is_empty() {
            continue;
        }
        if let Some(name) = named.take() {
            add_box(&mut steps, format!("{name}: {line}"));
        } else if let Some((name, text)) = box_of(&line)
            && number.is_none()
        {
            if text.is_empty() {
                named = Some(name.to_owned());
            } else {
                add_box(&mut steps, format!("{name}: {text}"));
            }
        } else if is_number(&line) {
            steps.extend(number.replace(line));
        } else {
            steps.push(match number.take() {
                Some(number) => format!("{number} {line}"),
                None => line,
            });
        }
        if steps.len() > MOST {
            return Err(Unfit::TooMany);
        }
    }
    steps.extend(number);
    if let Some(name) = named {
        add_box(&mut steps, name);
    }
    if steps.is_empty() {
        Err(Unfit::Empty)
    } else if steps.len() > MOST {
        Err(Unfit::TooMany)
    } else if steps.iter().any(|it| it.graphemes(true).count() > LONGEST) {
        Err(Unfit::TooLong)
    } else {
        Ok(steps.into_iter().map(Into::into).collect())
    }
}

impl Guide {
    fn new(steps: Vec<SharedString>, explains: bool) -> Self {
        Self {
            steps,
            at: 0,
            folded: false,
            explains,
            asked: false,
        }
    }

    fn is_finished(&self) -> bool {
        self.at >= self.steps.len()
    }

    fn step(&self, step: &GuideStep) -> Option<usize> {
        let last = self.steps.len();
        match step {
            GuideStep::Done => Some((self.at + 1).min(last)),
            GuideStep::Back => Some(self.at.saturating_sub(1)),
            GuideStep::Again => Some(0),
            _ => None,
        }
    }

    /// "2 of 4". A single one needs no number.
    fn place(&self) -> String {
        match self.steps.len() {
            _ if self.is_finished() => "All done".into(),
            1 => "Note".into(),
            all => format!("{} of {all}", self.at + 1),
        }
    }

    fn text(&self) -> SharedString {
        let finished = match self.steps.len() {
            1 => "Done.".into(),
            all => format!("All {all} steps are done.").into(),
        };
        self.steps.get(self.at).cloned().unwrap_or(finished)
    }

    /// What can be done now, the most likely first.
    fn choices(&self) -> Vec<(&'static str, GuideStep)> {
        if self.is_finished() {
            return vec![("Again", GuideStep::Again), ("Clear", GuideStep::Clear)];
        }
        let last = self.at + 1 == self.steps.len();
        let mut all = vec![(if last { "Finish" } else { "Done" }, GuideStep::Done)];
        if self.at > 0 {
            all.push(("Back", GuideStep::Back));
        }
        all
    }
}

impl BrowserWindow {
    /// The name in the menu of a page, or none if nobody is there to take it.
    pub(super) fn tell_helper(&self) {
        if self.private || self.choices.agent {
            return;
        }
        let name = self.company.it.as_ref().map(|it| it.name.clone());
        self.send(crate::Action::Engine(engine::EngineCommand::Helper(name)));
    }

    /// The user chose it in the menu of a page. `None` is more than anybody can follow.
    pub(super) fn take_guide(
        &mut self,
        selected: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.private || self.company.it.is_none() {
            return;
        }
        let steps = selected.map_or(Err(Unfit::TooMany), |text| steps_of(&text));
        let steps = match steps {
            Ok(steps) => steps,
            Err(why) => return self.say_done(why.words(), window, cx),
        };
        match &self.guide {
            Some(old) if !old.is_finished() => {
                let rows = vec![
                    Row::Title(format!("{} still has steps", self.helper()).into()),
                    Row::Note(format!("You are at {}.", old.place()).into()),
                    Row::Separator,
                    Row::new(
                        "Replace them",
                        "",
                        Choice::Guide(GuideStep::Replace(Rc::new(steps))),
                    ),
                    Row::new("Keep them", "", Choice::Nothing),
                ];
                self.show_popup(Anchor::MainMenu, rows, None, window, cx);
            }
            _ => self.begin_guide(steps, window, cx),
        }
    }

    fn begin_guide(
        &mut self,
        steps: Vec<SharedString>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let first = !std::mem::replace(&mut self.guide_explained, true);
        let place = Guide::new(steps, first);
        if !self.has_paper(window) {
            let name = self.helper();
            self.say_done(format!("{name} has your steps, up here."), window, cx);
        }
        self.guide = Some(place);
        cx.notify();
    }

    fn helper(&self) -> String {
        let it = self.company.it.as_ref();
        it.map_or_else(|| "dash".into(), |it| it.name.clone())
    }

    pub(super) fn guide_step(
        &mut self,
        step: GuideStep,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let in_popup = self.popup.is_at(Anchor::Guide);
        match step {
            GuideStep::Clear => self.forget_guide(cx),
            GuideStep::Replace(steps) => self.begin_guide(steps.to_vec(), window, cx),
            GuideStep::SendHome => {
                self.forget_guide(cx);
                self.switch_companion(false, window, cx);
            }
            step => {
                let was_open = self.has_open_guide();
                if let Some(guide) = &mut self.guide
                    && let Some(at) = guide.step(&step)
                {
                    guide.at = at;
                    guide.explains = false;
                }
                // Glad about it once, if it has nothing more important to do.
                if was_open && !self.has_open_guide() && !self.is_filmed() {
                    self.tell_news(News::TaskDone, window, cx);
                }
            }
        }
        self.guide_is_over(window, cx);
        if in_popup {
            if self.guide.is_some() {
                self.show_guide(window, cx);
            } else {
                self.hide_popup(cx);
            }
        }
        cx.notify();
    }

    /// What closing the window would lose of it, or nothing. The user is asked only once.
    pub(super) fn guide_ends(&self) -> String {
        // Windows does not wait for a list of steps.
        if self.session_ends {
            return String::new();
        }
        let guide = self
            .guide
            .as_ref()
            .filter(|it| !it.is_finished() && !it.asked);
        guide.map_or_else(String::new, |guide| {
            let name = self.helper();
            match guide.steps.len() {
                1 => format!("{name} still has your note. Closing forgets it. "),
                _ => format!(
                    "{name} still has your steps, at {}. Closing forgets them. ",
                    guide.place()
                ),
            }
        })
    }

    pub(super) fn guide_was_asked(&mut self) {
        if let Some(guide) = &mut self.guide {
            guide.asked = true;
        }
    }

    pub(super) fn forget_guide(&mut self, cx: &mut Context<Self>) {
        self.guide = None;
        cx.notify();
    }

    /// The steps would go with the companion. Returns whether the user is asked first.
    pub(super) fn guide_stops_leaving(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(guide) = self.guide.as_ref().filter(|it| !it.is_finished()) else {
            self.guide = None;
            return false;
        };
        let name = self.helper();
        let rows = vec![
            Row::Title(format!("{name} still has your steps").into()),
            Row::Note(format!("You are at {}. They would be forgotten.", guide.place()).into()),
            Row::Separator,
            Row::new(
                "Send home and forget them",
                "",
                Choice::Guide(GuideStep::SendHome),
            ),
            Row::new(format!("Keep {name} here"), "", Choice::Nothing),
        ];
        self.show_popup(Anchor::MainMenu, rows, None, window, cx);
        true
    }

    /// Whether the sidebar has room for the paper. Otherwise a button in the toolbar opens it.
    pub(super) fn has_paper(&self, window: &Window) -> bool {
        self.layout == Layout::Vertical
            && !self.is_slim()
            && window.viewport_size().height >= LOWEST
    }

    pub(super) fn has_open_guide(&self) -> bool {
        self.guide.as_ref().is_some_and(|it| !it.is_finished())
    }

    /// What the button takes from the address bar.
    pub(super) fn guide_button_width(&self, window: &Window) -> Pixels {
        if self.guide.is_some() && !self.has_paper(window) {
            theme::CONTROL + px(2.)
        } else {
            px(0.)
        }
    }

    pub(super) fn guide_button(
        &self,
        theme: &'static Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let guide = self.guide.as_ref().filter(|_| !self.has_paper(window))?;
        let label = format!("Steps from {}, {}", self.helper(), guide.place());
        let button = icon_button("guide", icons::PAPER, label, theme).occlude();
        let button = button.on_click(Self::on_click(cx, |this, window, cx| {
            if this.popup.just_closed != Some(Anchor::Guide) {
                this.show_guide(window, cx);
            }
        }));
        Some(button.into_any_element())
    }

    fn show_guide(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(guide) = &self.guide else { return };
        let mut rows = vec![
            Row::Title(format!("{} · {}", self.helper(), guide.place()).into()),
            Row::Note(guide.text()),
        ];
        if guide.explains {
            rows.push(Row::Note(FORGETS.into()));
        }
        rows.push(Row::Separator);
        let choices = guide.choices();
        let clears = choices.iter().any(|(_, step)| *step == GuideStep::Clear);
        for (label, step) in choices {
            rows.push(Row::new(label, "", Choice::Guide(step)));
        }
        if !clears {
            rows.push(Row::new("Clear", "", Choice::Guide(GuideStep::Clear)));
        }
        self.show_popup(Anchor::Guide, rows, None, window, cx);
    }

    /// Between the tabs and the companion. It takes room from the list, and covers no tab.
    pub(super) fn guide_paper(
        &self,
        theme: &'static Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let guide = self.guide.as_ref().filter(|_| self.has_paper(window))?;
        let does = |button: Stateful<Div>, step: GuideStep, cx: &mut Context<Self>| {
            button.on_click(Self::on_click(cx, move |this, window, cx| {
                this.guide_step(step.clone(), window, cx);
            }))
        };
        let (fold, says) = if guide.folded {
            (icons::UNFOLD, "Show the step")
        } else {
            (icons::FOLD, "Fold the paper")
        };
        let head = div()
            .flex()
            .items_center()
            .gap(theme::SPACE_1)
            .child(icon(icons::PAPER, theme.muted))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(theme::TEXT_SMALL)
                    .text_color(theme.muted)
                    .child(format!("{} · {}", self.helper(), guide.place())),
            )
            .child(
                small_button("guide-fold", fold, says, theme).on_click(Self::on_click(
                    cx,
                    |this, _, cx| {
                        if let Some(guide) = &mut this.guide {
                            guide.folded = !guide.folded;
                        }
                        cx.notify();
                    },
                )),
            )
            .child(does(
                small_button("guide-clear", icons::CLOSE, "Clear these steps", theme),
                GuideStep::Clear,
                cx,
            ));
        let card = div()
            .id("guide")
            .role(Role::Group)
            .aria_label(format!("Steps, {}", guide.place()))
            .flex_none()
            .flex()
            .flex_col()
            .gap(theme::SPACE_1)
            .p(theme::SPACE_2)
            .rounded(theme.shape.radius)
            .bg(theme.raised)
            .border(theme.shape.edge)
            .border_color(theme.border)
            .child(head);
        if guide.folded {
            return Some(card.into_any_element());
        }
        let text = guide.text();
        let is_long = text.len() > LONG;
        let words = div()
            .id(ElementId::NamedInteger(
                "guide-step".into(),
                guide.at as u64,
            ))
            .role(Role::Status)
            .aria_label(text.clone())
            .max_h(window.viewport_size().height * 0.3)
            .overflow_y_scroll()
            .child(text);
        let choices = guide.choices().into_iter().enumerate();
        let choices = choices.map(|(number, (label, what))| {
            let id = ["guide-next", "guide-other"][number.min(1)];
            let button = if number == 0 {
                main_button(id, label, theme)
            } else {
                quiet_button(id, label, theme)
            };
            does(button, what, cx).into_any_element()
        });
        let choices: Vec<_> = choices.collect();
        let open = is_long.then(|| {
            quiet_button("guide-open", "Read all", theme)
                .on_click(Self::on_click(cx, |this, window, cx| {
                    this.show_guide(window, cx)
                }))
        });
        let card = card
            .child(words)
            .when(guide.explains, |card| {
                card.child(
                    div()
                        .id("guide-forgets")
                        .role(Role::Status)
                        .aria_label(FORGETS)
                        .text_size(theme::TEXT_SMALL)
                        .text_color(theme.muted)
                        .child(FORGETS),
                )
            })
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(theme::SPACE_1)
                    .children(choices)
                    .children(open),
            );
        Some(card.into_any_element())
    }

    /// For tests: the place and whether it is folded, but never the text.
    pub fn describe_guide(&self) -> String {
        match &self.guide {
            None => "none".into(),
            Some(it) => {
                let folded = if it.folded { " folded" } else { "" };
                format!("{}{folded}", it.place())
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(text: &str) -> Vec<String> {
        steps_of(text)
            .unwrap()
            .iter()
            .map(ToString::to_string)
            .collect()
    }

    #[test]
    fn each_line_is_a_step() {
        assert_eq!(
            all(" one\r\n\r\n  two \rthree\u{2028}four"),
            ["one", "two", "three", "four"]
        );
        assert_eq!(
            all("1. Open it\n2) Close\tit"),
            ["1. Open it", "2) Close it"]
        );
        // As a cookery page has it, and a number that nothing follows.
        assert_eq!(
            all("Step 1\n\nMix it.\nSTEP 2:\nBake it.\n3."),
            ["Step 1 Mix it.", "STEP 2: Bake it.", "3."]
        );
        assert_eq!(all("Name\tCount\na | b\t2"), ["Name Count", "a | b 2"]);
        assert_eq!(all("Stepan 1\n350\n12345"), ["Stepan 1", "350", "12345"]);
    }

    #[test]
    fn a_box_belongs_to_the_step_before_it() {
        assert_eq!(
            all("Unplug it.\nWARNING\nIt is hot.\nOpen it.\nNote: Keep the screws.\nTIP Take two."),
            [
                "Unplug it. WARNING: It is hot.",
                "Open it. Note: Keep the screws. TIP: Take two."
            ]
        );
        // These are steps.
        let steps = [
            "Note the number.",
            "Tip it over.",
            "Info",
            "Important files go first",
        ];
        assert_eq!(all(&steps[..2].join("\n")), steps[..2]);
        assert_eq!(all(steps[3]), steps[3..]);
        // Before the first step, and at the end, no word is lost.
        assert_eq!(all("Caution:\nHot.\nGo"), ["Caution: Hot.", "Go"]);
        assert_eq!(all("Go\nWarning"), ["Go Warning"]);
        assert_eq!(all("Warning"), ["Warning"]);
        // Too long together, but not alone.
        let (step, text) = ("a".repeat(400), "b".repeat(200));
        assert_eq!(
            all(&format!("{step}\nWarning: {text}")),
            [step, format!("Warning: {text}")]
        );
        // The number of a step does not get lost to a box.
        assert_eq!(
            all("1.\nNote: read this\n2.\nGo"),
            ["1. Note: read this", "2. Go"]
        );
    }

    #[test]
    fn it_is_only_text() {
        assert_eq!(
            all("<img src=x onerror=alert(1)> & <b>"),
            ["<img src=x onerror=alert(1)> & <b>"]
        );
        // Nothing turns the reading around or hides.
        assert_eq!(all("a\u{202e}b\u{200b}c\0d\u{fffc}"), ["abcd"]);
        // A family and a flag stay whole.
        assert_eq!(all("👨‍👩‍👧 नमस्ते 🇮🇳"), ["👨‍👩‍👧 नमस्ते 🇮🇳"]);
    }

    #[test]
    fn too_much_is_refused_and_never_cut() {
        assert_eq!(steps_of(" \n\t\u{200b}\n"), Err(Unfit::Empty));
        assert_eq!(steps_of(&"a\n".repeat(30)).unwrap().len(), 30);
        assert_eq!(steps_of(&"a\n".repeat(31)), Err(Unfit::TooMany));
        let family = "👨‍👩‍👧".repeat(500);
        assert_eq!(all(&family), std::slice::from_ref(&family));
        assert_eq!(
            steps_of(&format!("ok\n{}", "é".repeat(501))),
            Err(Unfit::TooLong)
        );
    }

    #[test]
    fn the_steps_go_on_and_back() {
        let mut it = Guide::new(vec!["a".into(), "b".into()], true);
        let go = |it: &mut Guide, step| it.at = it.step(&step).unwrap();
        assert_eq!((it.place().as_str(), it.choices()[0].0), ("1 of 2", "Done"));
        go(&mut it, GuideStep::Back);
        assert_eq!(it.at, 0);
        go(&mut it, GuideStep::Done);
        assert_eq!(
            (it.place().as_str(), it.choices()[0].0),
            ("2 of 2", "Finish")
        );
        go(&mut it, GuideStep::Done);
        go(&mut it, GuideStep::Done);
        assert!(it.is_finished());
        assert_eq!(it.text(), "All 2 steps are done.");
        go(&mut it, GuideStep::Again);
        assert_eq!(it.text(), "a");
        assert_eq!(Guide::new(vec!["a".into()], false).place(), "Note");
    }
}
