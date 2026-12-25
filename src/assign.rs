//! Who plays with a mod file: the shared mods folder and those of the accounts.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use iced::widget::{Column, center, checkbox, column, row, scrollable};
use iced::{Alignment, Length};

use crate::app::{Launcher, Message};
use crate::look::{self, strong, words};
use crate::view::{Part, link, plain};
use crate::{apart, mods};

const OFF: &str = ".disabled";

/// A mods folder: an account's, or the shared one.
pub type Whose = Option<String>;

/// The question who gets some mod files.
pub struct Assign {
    pub files: Vec<PathBuf>,
    /// They come from outside the game, rather than being a mod that is in it.
    pub new: bool,
    pub picked: BTreeSet<Whose>,
    pub had: BTreeSet<Whose>,
    pub working: bool,
}

/// What [`apply`] is to do.
pub struct Job {
    pub game: PathBuf,
    pub files: Vec<PathBuf>,
    /// The accounts that get a mods folder of their own first.
    pub part: Vec<String>,
    pub add: Vec<Whose>,
    pub remove: Vec<Whose>,
}

fn mods_of(game: &Path, place: &Whose) -> PathBuf {
    match place {
        Some(name) => apart::folder(game, name),
        None => game.to_owned(),
    }
    .join("mods")
}

/// The name of a mod file when it is turned on; none for a file that is no mod.
pub fn name(file: &Path) -> Option<String> {
    let name = file.file_name()?.to_str()?;
    let name = name.strip_suffix(OFF).unwrap_or(name);
    let small = name.to_lowercase();
    (small.ends_with(".tmod") || small.ends_with(".zip")).then(|| name.to_owned())
}

/// The mod `name` in `mods`, turned on or off.
fn held(mods: &Path, name: &str) -> Option<PathBuf> {
    [mods.join(name), mods.join(format!("{name}{OFF}"))].into_iter().find(|file| file.is_file())
}

/// Which of `places` have the mod file `file`.
pub fn having(game: &Path, file: &Path, places: impl Iterator<Item = Whose>) -> BTreeSet<Whose> {
    let Some(name) = name(file) else {
        return BTreeSet::new();
    };
    places.filter(|place| held(&mods_of(game, place), &name).is_some()).collect()
}

/// Copies the files where they are to be, then removes them where they are not; returns the accounts
/// that have a mods folder of their own now, and why it stopped if it did.
pub fn apply(job: &Job) -> (Vec<String>, Result<(), String>) {
    let mut parted = Vec::new();
    for name in &job.part {
        if let Err(why) = apart::prepare(&job.game, name) {
            return (parted, Err(why));
        }
        parted.push(name.clone());
    }
    (parted, give(job))
}

fn give(job: &Job) -> Result<(), String> {
    for file in &job.files {
        let name = name(file).ok_or("That is not a mod file.")?;
        for place in &job.add {
            let mods = mods_of(&job.game, place);
            put(file, &mods, &name).map_err(|why| format!("{name} was not added: {why}."))?;
        }
        for place in &job.remove {
            let mods = mods_of(&job.game, place);
            if let Some(file) = held(&mods, &name) {
                mods::remove(mods.parent().unwrap_or(&mods), &file)?;
            }
        }
    }
    Ok(())
}

fn put(file: &Path, mods: &Path, name: &str) -> Result<(), String> {
    let old = held(mods, name);
    let same = |old: &PathBuf| fs::canonicalize(old).ok() == fs::canonicalize(file).ok();
    if old.as_ref().is_some_and(same) {
        return Ok(());
    }
    let told = |error: std::io::Error| error.to_string();
    fs::create_dir_all(mods).map_err(told)?;
    let part = mods.join(format!("{name}.part"));
    fs::copy(file, &part).map_err(told)?;
    if let Some(old) = old {
        mods::remove(mods.parent().unwrap_or(mods), &old)?;
    }
    fs::rename(part, mods.join(name)).map_err(told)
}

pub fn view<'a>(app: &'a Launcher, asked: &'a Assign) -> Part<'a> {
    let names: Vec<String> = asked.files.iter().filter_map(|file| name(file)).collect();
    let title = match names.as_slice() {
        [one] => format!("Who plays with {}?", look::short(one, 50)),
        many => format!("Who plays with these {} mods?", many.len()),
    };
    let ready = !asked.working;
    let tick = |label: String, place: Whose, on: bool, free: bool| -> Part<'a> {
        checkbox(on)
            .label(label)
            .on_toggle_maybe((ready && free).then_some(move |_| Message::AssignTo(place.clone())))
            .size(18)
            .text_size(15)
            .style(look::check)
            .into()
    };
    let shared = asked.picked.contains(&None);
    let mut places = vec![tick("Shared mods".into(), None, shared, true)];
    for account in app.accounts() {
        let place = Some(account.to_owned());
        let own = app.has_own_mods(account);
        let on = asked.picked.contains(&place) || (shared && !own);
        let label = if own {
            account.to_owned()
        } else if shared {
            format!("{account}, through the shared mods")
        } else if on {
            format!("{account}, which gets mods of its own: a copy of the shared ones and this")
        } else {
            format!("{account}, which plays with the shared mods now")
        };
        places.push(tick(label, place, on, own || !shared));
    }
    let places = scrollable(Column::with_children(places).spacing(10)).style(look::scroll);
    let label = match (asked.working, asked.new) {
        (true, _) => "Working",
        (false, true) => "Add",
        (false, false) => "Save",
    };
    let press = (ready && !asked.picked.is_empty()).then_some(Message::Assign);
    let trouble = app.mods.trouble.as_ref().map(|why| words(why.as_str(), 14.0, look::BAD));
    let none = asked
        .picked
        .is_empty()
        .then(|| words("Tick at least one, or go back and remove the mod.", 14.0, look::INK_2));
    let buttons = row![plain(label, press)]
        .push(ready.then(|| link("Back", Message::AssignEnd)))
        .spacing(18)
        .align_y(Alignment::Center);
    let whole = column![strong(title, 18.0), places]
        .push(none.filter(|_| !asked.new))
        .push(trouble)
        .push(buttons);
    center(whole.spacing(16).width(Length::Shrink).max_width(620)).padding([16, 28]).into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mods_are_told_from_other_files() {
        let name = |file: &str| name(Path::new(file));
        assert_eq!(name("a/Hat.tmod.disabled").as_deref(), Some("Hat.tmod"));
        assert_eq!(name("Hat.ZIP").as_deref(), Some("Hat.ZIP"));
        assert_eq!((name("hat.exe"), name("hat.tmod.part")), (None, None));
    }

    #[test]
    fn a_file_goes_to_who_is_to_have_it() {
        let dir = tempfile::tempdir().unwrap();
        let game = dir.path().join("Game");
        fs::create_dir_all(game.join("mods")).unwrap();
        fs::write(game.join("mods/old.tmod"), "old").unwrap();
        let file = dir.path().join("hat.tmod");
        fs::write(&file, "hat").unwrap();
        let anna = Some("anna".to_owned());
        let job = |part: &[&str], add: &[&Whose]| Job {
            game: game.clone(),
            files: vec![file.clone()],
            part: part.iter().map(|&name| name.to_owned()).collect(),
            add: add.iter().map(|&place| place.clone()).collect(),
            remove: Vec::new(),
        };
        let all = || [None, Some("anna".to_owned())].into_iter();
        let (parted, done) = apply(&job(&["anna"], &[&anna]));
        assert_eq!((parted, done), (vec!["anna".to_owned()], Ok(())));
        assert_eq!(having(&game, &file, all()), BTreeSet::from([anna.clone()]));
        assert_eq!(having(&game, Path::new("old.tmod"), all()).len(), 2);
        assert_eq!(apply(&job(&[], &[&None])).1, Ok(()));
        assert_eq!(having(&game, &file, all()).len(), 2);

        // From its own place it stays as it is.
        let own = Job { files: vec![game.join("mods/hat.tmod")], ..job(&[], &[&None]) };
        assert_eq!(apply(&own).1, Ok(()));
        assert_eq!(fs::read_to_string(game.join("mods/hat.tmod")).unwrap(), "hat");
    }
}
