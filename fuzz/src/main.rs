//! Gives odd input to everything in dash that reads what others wrote. See README.md.

use std::{
    alloc::{GlobalAlloc, Layout, System},
    collections::HashSet,
    fs,
    panic::{AssertUnwindSafe, catch_unwind},
    path::{Path, PathBuf},
    sync::{
        Mutex,
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::Relaxed},
    },
    time::{Duration, Instant},
};

mod targets;

const PLACES: usize = 65536;
const VALUES: usize = 1024;
/// Input that needs longer is a find: a page could stop dash with it.
const SLOW: Duration = Duration::from_secs(5);
/// More than any reader may need for the small inputs of this program.
const MOST_MEMORY: usize = 1500 << 20;

unsafe extern "C" {
    static mut dash_seen: [u8; PLACES];
    static dash_values: [u64; VALUES];
}

static NOW: Mutex<(Vec<u8>, String)> = Mutex::new((Vec::new(), String::new()));
static BEGAN: AtomicU64 = AtomicU64::new(0);
static USED: AtomicUsize = AtomicUsize::new(0);
static ENDING: AtomicBool = AtomicBool::new(false);

struct Counting;

#[global_allocator]
static MEMORY: Counting = Counting;

// SAFETY: Everything is done by the system's allocator. This only counts.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if USED.fetch_add(layout.size(), Relaxed) + layout.size() > MOST_MEMORY
            && !ENDING.swap(true, Relaxed)
        {
            keep("memory", &format!("{} MB at once", layout.size() >> 20));
            std::process::exit(3);
        }
        // SAFETY: As promised by the caller.
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, at: *mut u8, layout: Layout) {
        USED.fetch_sub(layout.size(), Relaxed);
        // SAFETY: As promised by the caller.
        unsafe { System.dealloc(at, layout) }
    }
}

fn hash(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |sum, byte| {
        (sum ^ u64::from(*byte)).wrapping_mul(0x100_0000_01b3)
    })
}

/// Writes down the input that is being tried.
fn keep(kind: &str, about: &str) {
    let now = NOW.try_lock();
    let Ok(now) = now else { return };
    let (input, name) = &*now;
    let folder = home().join("found");
    let _ = fs::create_dir_all(&folder);
    let file = folder.join(format!("{name}-{kind}-{:016x}", hash(input)));
    let _ = fs::write(&file, input);
    println!("FOUND {name} {kind}: {about}\n  {}", file.display());
}

fn home() -> PathBuf {
    std::env::var_os("DASH_FUZZ").map_or_else(|| "target/fuzz".into(), PathBuf::from)
}

/// Small and quick. The same start gives the same numbers.
struct Dice(u64);

impl Dice {
    fn roll(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }

    fn below(&mut self, end: usize) -> usize {
        (self.roll() >> 11) as usize % end.max(1)
    }
}

/// Changes one input into another.
fn change(dice: &mut Dice, input: &mut Vec<u8>, other: &[u8], words: &[&[u8]], most: usize) {
    for _ in 0..1 << dice.below(5) {
        let at = dice.below(input.len() + 1);
        let far = dice.below(4);
        let length = 1 + dice.below(match far {
            0 => input.len(),
            _ => 16,
        });
        let end = (at + length).min(input.len());
        match dice.below(14) {
            0 => drop(input.drain(at..end)),
            1 => {
                let part = input[at..end].to_vec();
                let times = 1 + dice.below(4);
                let to = dice.below(input.len() + 1);
                input.splice(to..to, part.repeat(times));
            }
            2 if at < input.len() => input[at] ^= 1 << dice.below(8),
            3 if at < input.len() => input[at] = dice.roll() as u8,
            4 if at < input.len() => {
                input[at] = [0, 1, 0x7f, 0x80, 0xff, b'"', b'<', b'\n'][dice.below(8)];
            }
            5 => input.insert(at, dice.roll() as u8),
            6 | 7 if !words.is_empty() => {
                let word = words[dice.below(words.len())];
                let end = match dice.below(2) {
                    0 => at,
                    _ => (at + word.len()).min(input.len()),
                };
                input.splice(at..end, word.iter().copied());
            }
            8 | 9 => {
                // SAFETY: Whole numbers that only this thread changes.
                let value = unsafe { (&raw const dash_values[dice.below(VALUES)]).read_volatile() };
                let value = value.wrapping_add(dice.below(3) as u64).wrapping_sub(1);
                let size = [1, 2, 4, 8][dice.below(4)];
                let bytes = match dice.below(3) {
                    0 => value.to_string().into_bytes(),
                    1 => value.to_le_bytes()[..size].to_vec(),
                    _ => value.to_be_bytes()[8 - size..].to_vec(),
                };
                let end = (at + bytes.len()).min(input.len());
                input.splice(at..end, bytes);
            }
            10 => {
                let odd = [
                    "0", "-1", "1e999", "18446744073709551615", "9223372036854775807",
                    "4294967296", "NaN", "\u{0}", "\u{202e}", "\u{e9}", "\u{1f600}", "",
                ][dice.below(12)];
                input.splice(at..end, odd.bytes());
            }
            11 if !other.is_empty() => {
                let from = dice.below(other.len());
                let to = (from + 1 + dice.below(other.len())).min(other.len());
                input.splice(at..end, other[from..to].iter().copied());
            }
            12 if at + 8 <= input.len() => {
                let value = [u64::MAX, 1 << 63, 1 << 32, 1 << 31, 0xffff_ffff][dice.below(5)];
                let size = [2, 4, 8][dice.below(3)];
                input[at..at + size].copy_from_slice(&value.to_be_bytes()[..size]);
            }
            13 if !other.is_empty() => {
                let from = dice.below(other.len());
                input.truncate(at);
                input.extend(&other[from..]);
            }
            _ => {}
        }
        input.truncate(most);
    }
}

/// How often each place was reached, as a rough size. True if this is new.
fn is_new(known: &mut [u8]) -> bool {
    let mut new = false;
    // SAFETY: Only this thread runs the code that writes there.
    let seen = unsafe { &mut *(&raw mut dash_seen) };
    for (seen, known) in seen.iter_mut().zip(known) {
        if *seen != 0 {
            let size = 1_u8 << (8 - seen.leading_zeros()).min(8).saturating_sub(1);
            if *known & size == 0 {
                *known |= size;
                new = true;
            }
            *seen = 0;
        }
    }
    new
}

fn main() {
    let mut words = std::env::args().skip(1);
    let name = words.next().unwrap_or_default();
    let Some(target) = targets::ALL.iter().find(|it| it.name == name) else {
        for target in targets::ALL {
            println!("{}", target.name);
        }
        return;
    };
    let scratch = home().join(format!("scratch-{name}"));
    fs::create_dir_all(&scratch).expect("a folder to work in");
    let second = words.next().unwrap_or_default();
    // Files instead of minutes: only these, once each.
    let given: Vec<_> = std::iter::once(second.clone()).chain(words).collect();
    if Path::new(&second).exists() {
        for file in given {
            let input = fs::read(&file).expect("a file");
            println!("{file}");
            (target.run)(&input, &scratch);
        }
        return;
    }
    let minutes: f64 = second.parse().unwrap_or(1.);
    NOW.lock().unwrap().1 = name.clone();

    let start = Instant::now();
    let places = Mutex::new(HashSet::new());
    std::panic::set_hook(Box::new(move |info| {
        let place = info.location().map(ToString::to_string).unwrap_or_default();
        // The same mistake once is enough.
        if places.lock().is_ok_and(|mut it| it.insert(place)) {
            keep("panic", &info.to_string());
        }
    }));
    std::thread::spawn(move || {
        loop {
            std::thread::sleep(Duration::from_millis(500));
            let began = BEGAN.load(Relaxed);
            let time = start.elapsed().as_millis() as u64;
            if began != 0 && time.saturating_sub(began) > SLOW.as_millis() as u64 {
                keep("slow", "more than 5 s");
                std::process::exit(4);
            }
        }
    });

    let corpus = home().join("corpus").join(&name);
    fs::create_dir_all(&corpus).expect("a folder for the inputs");
    let mut all: Vec<Vec<u8>> = (target.seeds)();
    let files = fs::read_dir(&corpus).into_iter().flatten().flatten();
    all.extend(files.filter_map(|it| fs::read(it.path()).ok()));
    if all.is_empty() {
        all.push(Vec::new());
    }
    let seeds = all.len();
    let mut known = vec![0_u8; PLACES];
    let clock = std::time::SystemTime::UNIX_EPOCH.elapsed().unwrap();
    let mut dice = Dice(clock.as_nanos() as u64 | 1);
    let (mut runs, mut stops, mut slowest) = (0_u64, 0_u64, Duration::ZERO);
    let end = Duration::from_secs_f64(minutes * 60.);
    let mut tell = Duration::from_secs(60);
    while start.elapsed() < end || runs < seeds as u64 {
        let is_seed = runs < seeds as u64;
        let input = if is_seed {
            all[runs as usize].clone()
        } else {
            // New ones are tried more often.
            let half = dice.below(2) * all.len() / 2;
            let from = half + dice.below(all.len() - half);
            let mut input = all[from].clone();
            let other = dice.below(all.len());
            change(&mut dice, &mut input, &all[other], target.words, target.most);
            input
        };
        NOW.lock().unwrap().0.clone_from(&input);
        let began = Instant::now();
        BEGAN.store(start.elapsed().as_millis() as u64 + 1, Relaxed);
        let result = catch_unwind(AssertUnwindSafe(|| (target.run)(&input, &scratch)));
        BEGAN.store(0, Relaxed);
        slowest = slowest.max(began.elapsed());
        runs += 1;
        stops += u64::from(result.is_err());
        if is_new(&mut known) && !is_seed {
            let _ = fs::write(corpus.join(format!("{:016x}", hash(&input))), &input);
            all.push(input);
        }
        if start.elapsed() > tell {
            tell += Duration::from_secs(120);
            let places = known.iter().filter(|it| **it != 0).count();
            println!("{name}: {runs} runs, {places} places, {} inputs", all.len());
        }
    }
    let places = known.iter().filter(|it| **it != 0).count();
    println!(
        "END {name}: {:.1} minutes, {runs} runs, {places} places reached, {} inputs kept, \
         {stops} stopped with a panic, slowest {} ms",
        start.elapsed().as_secs_f64() / 60.,
        all.len(),
        slowest.as_millis()
    );
    let _ = fs::remove_dir_all(&scratch);
}
