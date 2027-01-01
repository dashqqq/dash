//! What a theme costs while nothing happens: processor and memory of a new tab in the old look,
//! in some new ones, and of the gallery with all of them. `DASH_THEMES` names the ones to
//! measure, so that an older dash can be measured with what it has.

use std::{thread, time::Duration};

use anyhow::{Result, ensure};

use crate::{Dash, Profile, idle, processes};

const USUAL: &str = "dash,gothic-midnight,berry-post,frostline,velvet-library,gallery";
/// Starting and the first pages are over by then.
const SETTLE: Duration = Duration::from_secs(40);
const SAMPLE: Duration = Duration::from_secs(40);

/// For dash alone, and with its engine.
struct Cost {
    cpu: [f64; 2],
    mb: [f64; 2],
}

pub fn run(port: u16, runs: usize) -> Result<()> {
    let names = std::env::var("DASH_THEMES").unwrap_or_else(|_| USUAL.into());
    let names: Vec<_> = names.split(',').collect();
    let mut all: Vec<Vec<Cost>> = names.iter().map(|_| Vec::new()).collect();
    // Each once, and then again, so that what the PC does meanwhile hits all of them.
    for run in 1..=runs {
        for (name, costs) in names.iter().zip(&mut all) {
            let cost = one(port, name)?;
            println!(
                "run {run}: {name:<18} dash {:.2} % {:.1} MB, all {:.2} % {:.1} MB",
                cost.cpu[0], cost.mb[0], cost.cpu[1], cost.mb[1]
            );
            costs.push(cost);
        }
    }
    println!("\nmedian (min to max)");
    for (name, costs) in names.iter().zip(&all) {
        let of = |of: fn(&Cost) -> f64| {
            let mut list: Vec<_> = costs.iter().map(of).collect();
            list.sort_by(f64::total_cmp);
            let middle = list[list.len() / 2];
            format!(
                "{middle:.2} ({:.2} to {:.2})",
                list[0],
                list[list.len() - 1]
            )
        };
        println!(
            "{name:<18} dash CPU % {}, dash MB {}, all MB {}",
            of(|it| it.cpu[0]),
            of(|it| it.mb[0]),
            of(|it| it.mb[1])
        );
    }
    Ok(())
}

fn one(port: u16, name: &str) -> Result<Cost> {
    let page = format!("http://127.0.0.1:{port}/article");
    let mut dash = Dash::start_in(Profile::new()?, &["--tab", &page])?;
    let look = if name == "gallery" { "dash" } else { name };
    for command in [
        "resize 1200 780",
        "theme dark",
        &format!("look {look}"),
        "new-tab",
        "test-focus on",
    ] {
        dash.tell(command)?;
        thread::sleep(Duration::from_millis(300));
    }
    if name == "gallery" {
        dash.tell("settings")?;
        dash.tell("section 0")?;
    }
    thread::sleep(SETTLE);
    let root = dash.running.id();
    let split = idle::sample(root, SAMPLE)?;
    let own = split.get(processes::kind(root, root)).copied();
    let (mine, engine) = processes::held(root)?;
    let mb = |bytes: u64| bytes as f64 / 1048576.;
    dash.tell("quit")?;
    dash.ended_within(Duration::from_secs(20))?;
    ensure!(own.is_some(), "dash was not measured");
    Ok(Cost {
        cpu: [own.unwrap_or_default(), split.values().sum()],
        mb: [mb(mine.ram), mb(mine.ram + engine.ram)],
    })
}
