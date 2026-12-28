//! The app's part of an update: which dash may update itself, saying that a new version has
//! started, and starting the setup of the next one.

use std::{
    path::{Path, PathBuf},
    time::Duration,
};

use anyhow::{Context, Result, anyhow, bail};
use ui::UpdatePlace;
use update::{
    Key, Version, keys,
    notes::{Place, Stage},
};

use crate::{child, options::Options};

/// The program that the setup puts beside dash.
const REMOVER: &str = "dash-uninstall.exe";
/// So long the window has answered before dash says that it has started.
pub const ANSWERS: Duration = Duration::from_secs(2);
/// So long the data from before an update stays.
const KEPT: Duration = Duration::from_secs(7 * 24 * 60 * 60);

pub struct Updates {
    profile: PathBuf,
    /// Where dash is, if its setup has put it there.
    folder: Option<PathBuf>,
    is_first: bool,
    test: Option<(String, Key)>,
}

fn own() -> Result<Version> {
    Version::parse(env!("CARGO_PKG_VERSION")).context("dash has no version")
}

impl Updates {
    /// `None` for a test that does not ask for it. Reads two small files.
    pub fn new(options: &Options, is_usual: bool) -> Result<Option<Self>> {
        let test = match &options.updates_from {
            Some((server, key)) => {
                let key = update::unhex(key).context("that is no key")?;
                Some((server.clone(), key))
            }
            None if options.control => return Ok(None),
            None => None,
        };
        let place = Place::of(&options.profile_dir);
        let journal = place.journal();
        if journal
            .as_ref()
            .is_some_and(|it| it.stage == Stage::Returning)
        {
            bail!(
                "An update was being undone when it was interrupted. Your data is safe in {}.\n\n\
                 Start the setup of dash again. It finishes this first.",
                place.folder().display()
            );
        }
        let own = own()?;
        // Its setup looks after the usual profile only.
        let program = std::env::current_exe().ok();
        let folder = program.and_then(|it| Some(it.parent()?.to_owned()));
        let folder = folder.filter(|_| is_usual || test.is_some());
        let folder = folder.filter(|it| it.join(REMOVER).is_file());
        let is_first = journal.is_some_and(|it| {
            it.to == own && it.stage == Stage::Placed && !place.has_started(&own)
        });
        Ok(Some(Self {
            profile: options.profile_dir.clone(),
            folder,
            is_first,
            test,
        }))
    }

    pub fn for_window(&self) -> UpdatePlace {
        UpdatePlace {
            profile: self.profile.clone(),
            installed: self.folder.is_some(),
            is_first: self.is_first,
            test: self.test.clone(),
        }
    }

    /// Call last, when nothing holds the profile any more. Returns the number of its process.
    pub fn start_setup(&self) -> Result<u32> {
        let folder = self.folder.as_deref().context("dash was not installed")?;
        let place = Place::of(&self.profile);
        let keys = match &self.test {
            Some((_, key)) => vec![*key],
            None => keys::trusted(),
        };
        let refused = |it| anyhow!("the setup is not good any more: {it:?}");
        // Checked once more, and nobody can change it before it runs.
        let (news, file) = update::waiting(&place, &keys).map_err(refused)?;
        news.is_newer(&own()?, None).map_err(refused)?;
        let args = [
            "--after-dash".into(),
            format!("--folder={}", folder.display()),
        ];
        let started = child::start(&place.setup(), &args);
        drop(file);
        started
    }
}

/// The setup waits for this. Without an update it writes nothing.
pub fn say_started(profile: &Path) {
    let done = own().and_then(|own| Ok(Place::of(profile).note_start(&own)?));
    if let Err(error) = done {
        tracing::error!(%error, "the setup does not learn that dash has started");
    }
}

/// Deletes what an update has left: its setup at once, and the data from before after a week.
pub fn tidy(profile: &Path) {
    let place = Place::of(profile);
    let Some(journal) = place.journal() else {
        return;
    };
    if own().is_ok_and(|own| journal.to == own) {
        place.drop_setup();
    }
    let is_over = matches!(journal.stage, Stage::Placed | Stage::Good | Stage::Back);
    if is_over
        && place.age().is_some_and(|age| age > KEPT)
        && let Err(error) = place.drop_copy()
    {
        tracing::warn!(%error, "the data from before the update could not be deleted");
    }
}
