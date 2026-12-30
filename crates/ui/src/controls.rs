//! The controls that every screen is made of. See `docs/design/SYSTEM.md`.

use gpui::{
    AnyElement, App, Bounds, Entity, Focusable, FontWeight, Pixels, Rgba, Role, SharedString,
    Stateful, Window, canvas, div, fill, point, prelude::*, px, size, svg,
};

use crate::{
    motion::{self, surface},
    text_input::TextInput,
    theme::{self, Theme},
};

pub fn icon(name: &'static str, color: Rgba) -> impl IntoElement {
    svg()
        .path(name)
        .size(theme::ICON)
        .flex_none()
        .text_color(color)
}

fn no_color() -> gpui::Hsla {
    gpui::transparent_black()
}

/// The width of the ring around what the keyboard has reached.
const RING: Pixels = px(2.);

/// Something round about to be pressed. The focus ring is there all the time, but seen
/// only when the keyboard is used.
fn pressable(
    id: &'static str,
    label: SharedString,
    radius: Pixels,
    theme: &'static Theme,
) -> Stateful<gpui::Div> {
    div()
        .id(id)
        .role(Role::Button)
        .aria_label(label)
        .relative()
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded(radius)
        .tab_index(0)
        .border(RING)
        .border_color(no_color())
        .focus_visible(|button| button.border_color(theme.accent))
}

pub fn icon_button(
    id: &'static str,
    name: &'static str,
    label: impl Into<SharedString>,
    theme: &'static Theme,
) -> Stateful<gpui::Div> {
    let radius = theme.shape.radius;
    pressable(id, label.into(), radius, theme)
        .size(theme::CONTROL)
        .child(surface(theme.hover, theme.selected, radius).grow(RING))
        .child(icon(name, theme.text))
}

/// As `icon_button`, inside a row.
pub fn small_button(
    id: &'static str,
    name: &'static str,
    label: &'static str,
    theme: &'static Theme,
) -> Stateful<gpui::Div> {
    let radius = theme.shape.small;
    pressable(id, label.into(), radius, theme)
        .size(theme::SMALL_CONTROL)
        .child(surface(theme.selected, theme.border, radius).grow(RING))
        .child(icon(name, theme.text))
}

pub fn text_button(
    id: &'static str,
    label: impl Into<SharedString>,
    theme: &'static Theme,
) -> Stateful<gpui::Div> {
    let label = label.into();
    let radius = theme.shape.radius;
    let edge = if theme.is_high_contrast() || theme.shape.pixels {
        theme.border.into()
    } else {
        no_color()
    };
    pressable(id, label.clone(), radius, theme)
        .h(theme::CONTROL)
        .px(theme::SPACE_3)
        .border_color(edge)
        .bg(theme.hover)
        .child(surface(theme.selected, theme.border, radius))
        .child(div().relative().child(label))
}

/// The one thing that a screen is for.
pub fn main_button(
    id: &'static str,
    label: impl Into<SharedString>,
    theme: &'static Theme,
) -> Stateful<gpui::Div> {
    let label = label.into();
    let radius = theme.shape.radius;
    let shade = |part| Rgba {
        a: part,
        ..theme.on_accent
    };
    pressable(id, label.clone(), radius, theme)
        .h(theme::CONTROL)
        .px(theme::SPACE_4)
        .bg(theme.accent)
        .border_color(theme.accent)
        .text_color(theme.on_accent)
        .font_weight(FontWeight::SEMIBOLD)
        .focus_visible(|button| button.border_color(theme.text))
        .child(surface(shade(0.08), shade(0.18), radius).grow(RING))
        .child(div().relative().child(label))
}

/// Only its words until it is pointed at.
pub fn quiet_button(
    id: &'static str,
    label: impl Into<SharedString>,
    theme: &'static Theme,
) -> Stateful<gpui::Div> {
    let label = label.into();
    let radius = theme.shape.radius;
    pressable(id, label.clone(), radius, theme)
        .h(theme::CONTROL)
        .px(theme::SPACE_3)
        .text_color(theme.muted)
        .child(surface(theme.hover, theme.selected, radius).grow(RING))
        .child(div().relative().child(label))
}

/// The frame around a text field.
pub fn field(
    input: &Entity<TextInput>,
    theme: &'static Theme,
    window: &Window,
    cx: &App,
) -> gpui::Div {
    let focused = input.focus_handle(cx).is_focused(window);
    div()
        .flex_1()
        .h(theme::CONTROL)
        .px(theme::SPACE_2)
        .flex()
        .items_center()
        .rounded(theme.shape.radius)
        .bg(theme.raised)
        .border(theme.shape.edge)
        .border_color(if focused { theme.accent } else { theme.border })
        .child(div().flex_1().min_w_0().child(input.clone()))
}

pub fn switch(
    id: impl Into<gpui::ElementId>,
    label: impl Into<SharedString>,
    on: bool,
    theme: &'static Theme,
) -> Stateful<gpui::Div> {
    let id = id.into();
    let name = gpui::ElementId::Name(format!("{id}-knob").into());
    let radius = |height: Pixels| theme.shape.radius.min(height / 2.);
    let draw = move |area: Bounds<Pixels>, (), window: &mut Window, _: &mut App| {
        let part = motion::to(window, name, f32::from(on), motion::MARK).clamp(0., 1.);
        let edge = theme::mix(theme.muted, theme.accent, part);
        let track = theme::mix(theme.raised, theme.accent, part);
        window.paint_quad(
            fill(area, track)
                .corner_radii(radius(area.size.height))
                .border_widths(px(1.5))
                .border_color(edge),
        );
        let side = area.size.height - px(8.);
        let way = area.size.width - area.size.height;
        let origin = area.origin + point(px(4.) + way * part, px(4.));
        let knob = theme::mix(theme.muted, theme.on_accent, part);
        window.paint_quad(
            fill(Bounds::new(origin, size(side, side)), knob).corner_radii(radius(side)),
        );
    };
    div()
        .id(id)
        .role(Role::Switch)
        .aria_label(label)
        .aria_toggled(if on {
            gpui::accesskit::Toggled::True
        } else {
            gpui::accesskit::Toggled::False
        })
        .tab_index(0)
        .relative()
        .flex_none()
        .p(px(2.))
        .rounded(theme.shape.radius.max(px(2.)) * 1.6)
        .border(RING)
        .border_color(no_color())
        .focus_visible(|it| it.border_color(theme.accent))
        .child(
            surface(
                theme.selected,
                theme.border,
                theme.shape.radius.max(px(2.)) * 1.6,
            )
            .grow(RING),
        )
        .child(canvas(|_, _, _| {}, draw).w(px(36.)).h(px(20.)))
}

type Pick = Box<dyn Fn(&usize, &mut Window, &mut App)>;

/// A few choices side by side. The marker slides to the chosen one.
pub fn segments(
    id: &'static str,
    about: &'static str,
    names: &[&'static str],
    chosen: usize,
    theme: &'static Theme,
    pick: Pick,
) -> impl IntoElement + use<> {
    const WIDTH: Pixels = px(84.);
    const EDGE: Pixels = px(3.);
    let pick = std::rc::Rc::new(pick);
    let radius = theme.shape.radius;
    let inner = (radius - EDGE).max(px(0.));
    let marker = move |area: Bounds<Pixels>, (), window: &mut Window, _: &mut App| {
        let at = motion::to(window, id, chosen as f32, motion::MARK);
        let place = Bounds::new(
            area.origin + point(WIDTH * at, px(0.)),
            size(WIDTH, area.size.height),
        );
        let quad = fill(place, theme.accent).corner_radii(inner);
        window.paint_quad(quad);
    };
    let parts = names.iter().enumerate().map(|(index, &name)| {
        let pick = pick.clone();
        let shade = |part| Rgba {
            a: part,
            ..theme.on_accent
        };
        let touched = match index == chosen {
            true => surface(shade(0.08), shade(0.18), inner),
            false => surface(theme.selected, theme.border, inner),
        };
        div()
            .id((id, index))
            .relative()
            .role(Role::RadioButton)
            .aria_label(format!("{about}: {name}"))
            .aria_selected(index == chosen)
            .w(WIDTH)
            .h_full()
            .flex()
            .items_center()
            .justify_center()
            .rounded(inner)
            .tab_index(0)
            .border(RING)
            .border_color(no_color())
            .focus_visible(|part| part.border_color(theme.text))
            .when(index == chosen, |part| part.text_color(theme.on_accent))
            .child(touched.grow(RING))
            .child(div().relative().child(name))
            .on_click(move |_, window, cx| pick(&index, window, cx))
    });
    let parts: Vec<_> = parts.collect();
    div()
        .relative()
        .flex_none()
        .flex()
        .h(theme::CONTROL)
        .p(EDGE)
        .rounded(radius)
        .bg(theme.hover)
        .when(theme.is_high_contrast(), |it| {
            it.border_1().border_color(theme.border)
        })
        .child(
            canvas(|_, _, _| {}, marker)
                .absolute()
                .left(EDGE)
                .top(EDGE)
                .bottom(EDGE)
                .w(WIDTH * names.len() as f32),
        )
        .children(parts)
}

// Titles

/// The title of a screen.
pub fn title(text: impl Into<SharedString>, theme: &'static Theme) -> AnyElement {
    big(text.into(), theme::TEXT_TITLE, 3., theme)
}

/// The words on the page of a new tab.
pub fn hero(text: impl Into<SharedString>, theme: &'static Theme) -> AnyElement {
    big(text.into(), theme::TEXT_HERO, 5., theme)
}

fn big(text: SharedString, height: Pixels, dot: f32, theme: &'static Theme) -> AnyElement {
    let words = div()
        .id("title")
        .role(Role::Heading)
        .aria_label(text.clone())
        .flex_none()
        .text_color(theme.text);
    if theme.shape.pixels && text.chars().all(|letter| glyph(letter).is_some()) {
        return words
            .child(pixel_text(&text, dot, theme))
            .into_any_element();
    }
    words
        .text_size(height)
        .line_height(height * 1.25)
        .font_weight(FontWeight::SEMIBOLD)
        .child(text)
        .into_any_element()
}

const LETTER: (usize, usize) = (5, 7);

/// Letters of large squares, sharp at every scaling, with a shadow in the accent.
fn pixel_text(text: &str, dot: f32, theme: &'static Theme) -> impl IntoElement + use<> {
    let letters: Vec<[u8; 7]> = text.chars().filter_map(glyph).collect();
    let width = letters.len() * (LETTER.0 + 1);
    let draw = move |area: Bounds<Pixels>, (), window: &mut Window, _: &mut App| {
        let scale = window.scale_factor();
        let device = (dot * scale).round().max(1.);
        let start = (area.origin.x * scale, area.origin.y * scale);
        let (left, top) = (f32::from(start.0).round(), f32::from(start.1).round());
        for (color, shift) in [(theme.accent, 1.), (theme.text, 0.)] {
            let shift = shift * (device / 2.).round();
            for (place, letter) in letters.iter().enumerate() {
                for (y, row) in letter.iter().enumerate() {
                    for x in (0..LETTER.0).filter(|x| row >> (LETTER.0 - 1 - x) & 1 == 1) {
                        let x = (place * (LETTER.0 + 1) + x) as f32 * device;
                        let origin = point(
                            px((left + x + shift) / scale),
                            px((top + y as f32 * device + shift) / scale),
                        );
                        let side = px(device / scale);
                        window.paint_quad(fill(Bounds::new(origin, size(side, side)), color));
                    }
                }
            }
        }
    };
    canvas(|_, _, _| {}, draw)
        .w(px(width as f32 * dot))
        .h(px((LETTER.1 + 1) as f32 * dot))
}

/// Seven rows of five dots. The highest bit is on the left.
fn glyph(letter: char) -> Option<[u8; 7]> {
    Some(match letter.to_ascii_uppercase() {
        'A' => [0x0e, 0x11, 0x11, 0x1f, 0x11, 0x11, 0x11],
        'B' => [0x1e, 0x11, 0x11, 0x1e, 0x11, 0x11, 0x1e],
        'C' => [0x0e, 0x11, 0x10, 0x10, 0x10, 0x11, 0x0e],
        'D' => [0x1e, 0x11, 0x11, 0x11, 0x11, 0x11, 0x1e],
        'E' => [0x1f, 0x10, 0x10, 0x1e, 0x10, 0x10, 0x1f],
        'F' => [0x1f, 0x10, 0x10, 0x1e, 0x10, 0x10, 0x10],
        'G' => [0x0e, 0x11, 0x10, 0x17, 0x11, 0x11, 0x0e],
        'H' => [0x11, 0x11, 0x11, 0x1f, 0x11, 0x11, 0x11],
        'I' => [0x0e, 0x04, 0x04, 0x04, 0x04, 0x04, 0x0e],
        'J' => [0x07, 0x02, 0x02, 0x02, 0x02, 0x12, 0x0c],
        'K' => [0x11, 0x12, 0x14, 0x18, 0x14, 0x12, 0x11],
        'L' => [0x10, 0x10, 0x10, 0x10, 0x10, 0x10, 0x1f],
        'M' => [0x11, 0x1b, 0x15, 0x15, 0x11, 0x11, 0x11],
        'N' => [0x11, 0x19, 0x15, 0x13, 0x11, 0x11, 0x11],
        'O' => [0x0e, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0e],
        'P' => [0x1e, 0x11, 0x11, 0x1e, 0x10, 0x10, 0x10],
        'Q' => [0x0e, 0x11, 0x11, 0x11, 0x15, 0x12, 0x0d],
        'R' => [0x1e, 0x11, 0x11, 0x1e, 0x14, 0x12, 0x11],
        'S' => [0x0f, 0x10, 0x10, 0x0e, 0x01, 0x01, 0x1e],
        'T' => [0x1f, 0x04, 0x04, 0x04, 0x04, 0x04, 0x04],
        'U' => [0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0e],
        'V' => [0x11, 0x11, 0x11, 0x11, 0x11, 0x0a, 0x04],
        'W' => [0x11, 0x11, 0x11, 0x15, 0x15, 0x1b, 0x11],
        'X' => [0x11, 0x11, 0x0a, 0x04, 0x0a, 0x11, 0x11],
        'Y' => [0x11, 0x11, 0x0a, 0x04, 0x04, 0x04, 0x04],
        'Z' => [0x1f, 0x01, 0x02, 0x04, 0x08, 0x10, 0x1f],
        ' ' => [0; 7],
        '?' => [0x0e, 0x11, 0x01, 0x06, 0x04, 0x00, 0x04],
        '!' => [0x04, 0x04, 0x04, 0x04, 0x04, 0x00, 0x04],
        _ => return None,
    })
}
