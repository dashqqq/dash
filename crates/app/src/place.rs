//! Where the window was, and where it can be now. Only numbers: see `native::screens`.

/// Left, top, right and bottom, in pixels of the whole desktop.
pub type Edges = [i32; 4];

/// What dash would like at its first start, and the least it can be used with.
const WISH: [f32; 2] = [1200., 800.];
const LEAST: [f32; 2] = [500., 360.];
/// Rounding may move an edge by so much. That is no reason to move a window.
const SLACK: i32 = 2;

#[derive(Clone, Debug, PartialEq)]
pub struct Screen {
    /// The number by which Windows and GPUI know it now.
    pub id: u64,
    /// The same after a restart.
    pub name: String,
    pub whole: Edges,
    /// Without the taskbar and other bars.
    pub free: Edges,
    /// 1.5 for 150 %.
    pub scale: f32,
    pub main: bool,
}

/// The visible window, without the border that Windows adds for the mouse.
#[derive(Clone, Debug, PartialEq)]
pub struct Spot {
    /// From the corner of its screen, in pixels.
    left: i32,
    top: i32,
    /// Independent of the scale, like everything that dash draws.
    width: f32,
    height: f32,
    screen: String,
    /// How large that was, independent of the scale.
    screen_size: [f32; 2],
    pub maximized: bool,
}

/// Where to open, in pixels of the desktop.
#[derive(Clone, Debug, PartialEq)]
pub struct Opening {
    pub screen: Screen,
    pub edges: Edges,
    /// Independent of the scale. Smaller than usual on a very small screen.
    pub least: [f32; 2],
    pub maximized: bool,
}

fn size(edges: Edges) -> [i32; 2] {
    [edges[2] - edges[0], edges[3] - edges[1]]
}

impl Screen {
    fn logical(&self, edges: Edges) -> [f32; 2] {
        size(edges).map(|it| it as f32 / self.scale)
    }
}

impl Spot {
    pub fn of(edges: Edges, maximized: bool, screen: &Screen) -> Self {
        let [width, height] = screen.logical(edges);
        Self {
            left: edges[0] - screen.whole[0],
            top: edges[1] - screen.whole[1],
            width,
            height,
            screen: screen.name.clone(),
            screen_size: screen.logical(screen.whole),
            maximized,
        }
    }

    /// The same window, maximized on this screen.
    pub fn maximized_on(&self, screen: &Screen) -> Self {
        if self.screen == screen.name {
            return Self {
                maximized: true,
                ..self.clone()
            };
        }
        // In the middle there, when it is not maximized any more.
        Self::middle([self.width, self.height], true, screen)
    }

    /// For a window that does not remember where it was.
    pub fn usual_on(screen: &Screen) -> Self {
        Self::middle(WISH, false, screen)
    }

    fn middle(wish: [f32; 2], maximized: bool, screen: &Screen) -> Self {
        let room = size(screen.free);
        let size = [0, 1].map(|side| ((wish[side] * screen.scale).round() as i32).min(room[side]));
        let left = screen.free[0] + (room[0] - size[0]) / 2;
        let top = screen.free[1] + (room[1] - size[1]) / 2;
        let edges = [left, top, left + size[0], top + size[1]];
        Self::of(edges, maximized, screen)
    }

    pub fn write(&self) -> String {
        let Self {
            left,
            top,
            width,
            height,
            screen,
            screen_size: [wide, high],
            maximized,
        } = self;
        let state = if *maximized { "maximized" } else { "normal" };
        format!("{left} {top} {width} {height} {wide} {high} {state} {screen}")
    }

    /// `None` if it makes no sense, for example after damage to the file.
    pub fn read(text: &str) -> Option<Self> {
        let mut words = text.splitn(8, ' ');
        let mut number = || {
            words
                .next()?
                .parse::<f32>()
                .ok()
                .filter(|it| it.is_finite())
        };
        let (left, top) = (number()?, number()?);
        let (width, height) = (number()?, number()?);
        let screen_size = [number()?, number()?];
        let maximized = match words.next()? {
            "maximized" => true,
            "normal" => false,
            _ => return None,
        };
        let sizes = [width, height, screen_size[0], screen_size[1]];
        if sizes.iter().any(|it| !(1. ..100_000.).contains(it))
            || [left, top].iter().any(|it| it.abs() > 100_000.)
        {
            return None;
        }
        Some(Self {
            left: left as i32,
            top: top as i32,
            width,
            height,
            screen: words.next()?.to_owned(),
            screen_size,
            maximized,
        })
    }
}

/// Exactly where it was if all of it can be seen there. If its screen is gone or smaller, in the
/// middle of the main one. `None` only without any screen.
pub fn open_at(spot: Option<&Spot>, screens: &[Screen]) -> Option<Opening> {
    let main = screens.iter().find(|it| it.main).or(screens.first())?;
    let home = spot.and_then(|spot| {
        let screen = screens.iter().find(|it| it.name == spot.screen)?;
        let now = screen.logical(screen.whole);
        let smaller = (0..2).any(|side| now[side] + 1. < spot.screen_size[side]);
        (!smaller).then_some((spot, screen))
    });
    let screen = home.map_or(main, |(_, screen)| screen);
    let room = size(screen.free);
    let [wide, high] = spot.map_or(WISH, |spot| [spot.width, spot.height]);
    // A window that was made very small by a fault would be hard to find again.
    let most = |side: usize, wish: f32| {
        let pixels = (wish.max(LEAST[side]) * screen.scale).round() as i32;
        pixels.min(room[side])
    };
    let (width, height) = (most(0, wide), most(1, high));
    let edges = match home {
        Some((spot, _)) => {
            let (left, top) = (screen.whole[0] + spot.left, screen.whole[1] + spot.top);
            let whole = (wide * screen.scale, high * screen.scale);
            let was = [
                left,
                top,
                left + whole.0.round() as i32,
                top + whole.1.round() as i32,
            ];
            if in_view(was, screens) && wide >= LEAST[0] && high >= LEAST[1] {
                was
            } else {
                let left = left.min(screen.free[2] - width).max(screen.free[0]);
                let top = top.min(screen.free[3] - height).max(screen.free[1]);
                [left, top, left + width, top + height]
            }
        }
        None => {
            let left = screen.free[0] + (room[0] - width) / 2;
            let top = screen.free[1] + (room[1] - height) / 2;
            [left, top, left + width, top + height]
        }
    };
    let free = screen.logical(screen.free);
    Some(Opening {
        screen: screen.clone(),
        edges,
        least: [LEAST[0].min(free[0]), LEAST[1].min(free[1])],
        maximized: spot.is_some_and(|spot| spot.maximized),
    })
}

/// Whether every part is on some screen, and not under a bar. It may be on two of them.
fn in_view(edges: Edges, screens: &[Screen]) -> bool {
    let [left, top, right, bottom] = edges;
    let edges = [left + SLACK, top + SLACK, right - SLACK, bottom - SLACK];
    let area = |[left, top, right, bottom]: Edges| {
        i64::from((right - left).max(0)) * i64::from((bottom - top).max(0))
    };
    let seen = screens.iter().map(|screen| {
        let [left, top, right, bottom] = screen.free;
        area([
            edges[0].max(left),
            edges[1].max(top),
            edges[2].min(right),
            edges[3].min(bottom),
        ])
    });
    area(edges) > 0 && seen.sum::<i64>() >= area(edges)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn screen(name: &str, whole: Edges, scale: f32) -> Screen {
        Screen {
            id: 1,
            name: name.into(),
            whole,
            free: whole,
            scale,
            main: name == "main",
        }
    }

    fn main() -> Screen {
        screen("main", [0, 0, 1920, 1080], 1.)
    }

    fn portrait() -> Screen {
        screen("portrait", [-1080, 0, 0, 1920], 1.)
    }

    /// Everything, the title bar included, is on this screen and not under a bar.
    #[track_caller]
    fn is_inside(opening: &Opening, name: &str) {
        let (edges, free) = (opening.edges, opening.screen.free);
        assert_eq!(opening.screen.name, name);
        assert!(edges[0] >= free[0] && edges[1] >= free[1], "{edges:?}");
        assert!(edges[2] <= free[2] && edges[3] <= free[3], "{edges:?}");
    }

    #[test]
    fn it_opens_where_it_was() {
        let screens = [main(), portrait()];
        for (edges, home) in [
            ([100, 60, 1300, 900], &screens[0]),
            ([-1000, 700, -100, 1800], &screens[1]),
            // Half of the screen, right to its edges.
            ([960, 0, 1920, 1080], &screens[0]),
            // On both.
            ([-300, 100, 700, 900], &screens[0]),
        ] {
            let spot = Spot::of(edges, false, home);
            let again = Spot::read(&spot.write()).unwrap();
            assert_eq!(again, spot);
            let opening = open_at(Some(&again), &screens).unwrap();
            assert_eq!((opening.edges, opening.maximized), (edges, false));
        }
    }

    #[test]
    fn a_screen_that_moved_takes_the_window_along() {
        let spot = Spot::of([-1000, 700, -100, 1800], true, &portrait());
        let mut moved = portrait();
        moved.whole = [1920, 0, 3000, 1920];
        moved.free = moved.whole;
        let opening = open_at(Some(&spot), &[main(), moved]).unwrap();
        assert_eq!(opening.edges, [2000, 700, 2900, 1800]);
        assert!(opening.maximized);
    }

    #[test]
    fn without_its_screen_it_comes_to_the_main_one() {
        let tall = Spot::of([-1080, 0, 0, 1920], false, &portrait());
        let opening = open_at(Some(&tall), &[main()]).unwrap();
        is_inside(&opening, "main");
        assert_eq!(opening.edges, [420, 0, 1500, 1080]);
        // The part that was on the other screen is not lost.
        let both = Spot::of([-300, 100, 700, 900], false, &main());
        let opening = open_at(Some(&both), &[main()]).unwrap();
        assert_eq!(opening.edges, [0, 100, 1000, 900]);
        // The same screen with fewer pixels, or with larger text.
        for smaller in [
            screen("portrait", [-768, 0, 0, 1024], 1.),
            screen("portrait", [-1080, 0, 0, 1920], 1.5),
        ] {
            let opening = open_at(Some(&tall), &[main(), smaller]).unwrap();
            is_inside(&opening, "main");
        }
    }

    #[test]
    fn a_private_window_opens_on_the_screen_in_use() {
        let screens = [main(), portrait()];
        for (screen, edges) in [
            (&screens[0], [360, 140, 1560, 940]),
            // Not wider than the screen.
            (&screens[1], [-1080, 560, 0, 1360]),
        ] {
            let opening = open_at(Some(&Spot::usual_on(screen)), &screens).unwrap();
            assert_eq!((opening.edges, opening.maximized), (edges, false));
            is_inside(&opening, &screen.name);
        }
    }

    #[test]
    fn a_new_bar_does_not_cover_the_title_bar() {
        let spot = Spot::of([100, 0, 1300, 900], false, &main());
        let mut barred = main();
        barred.free = [0, 28, 1920, 1032];
        let opening = open_at(Some(&spot), &[barred]).unwrap();
        is_inside(&opening, "main");
        assert_eq!(opening.edges, [100, 28, 1300, 928]);
    }

    #[test]
    fn the_first_start_fits_every_screen() {
        for (width, height, scale) in [
            (1920, 1080, 1.),
            (1366, 768, 1.),
            (1366, 768, 1.5),
            (1920, 1080, 2.),
            (1280, 720, 2.),
            (1024, 600, 1.25),
            (3840, 2160, 3.),
            (800, 1280, 1.5),
        ] {
            let mut it = screen("main", [0, 0, width, height], scale);
            it.free[3] -= (48. * scale) as i32;
            let opening = open_at(None, std::slice::from_ref(&it)).unwrap();
            is_inside(&opening, "main");
            let [wide, high] = it.logical(opening.edges);
            assert!(wide <= WISH[0] + 1. && high <= WISH[1] + 1.);
            // Windows must not make it larger again.
            assert!(opening.least[0] <= wide + 1. && opening.least[1] <= high + 1.);
        }
        let opening = open_at(None, &[main()]).unwrap();
        assert_eq!(opening.edges, [360, 140, 1560, 940]);
        assert!(open_at(None, &[]).is_none());
    }

    #[test]
    fn nonsense_is_not_used() {
        for text in [
            "",
            "1 2 3",
            "a b c d e f normal x",
            "0 0 NaN 5 5 5 normal x",
            "0 0 -5 5 5 5 normal x",
            "0 0 1e30 5 5 5 normal x",
            "9999999 0 800 600 1920 1080 normal x",
            "0 0 800 600 1920 1080 sideways x",
            "0 0 800 600 1920 1080 normal",
        ] {
            assert_eq!(Spot::read(text), None, "{text}");
        }
        // Too small to be found.
        let tiny = Spot::of([500, 500, 510, 505], false, &main());
        let opening = open_at(Some(&tiny), &[main()]).unwrap();
        assert_eq!(size(opening.edges), LEAST.map(|it| it as i32));
    }
}
