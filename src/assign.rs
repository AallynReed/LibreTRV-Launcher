//! Who plays with a mod file: the shared mods folder and those of the accounts.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use btt_core::modfile::{TroveMod, format};
use iced::widget::{Column, center, checkbox, column, row, scrollable};
use iced::{Alignment, Length};

use crate::app::{Launcher, Message};
use crate::keys::reach;
use crate::look::{self, strong, words};
use crate::view::{Part, link, plain};
use crate::{apart, mods};

pub const OFF: &str = ".disabled";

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

/// Whether `file` is a modpack, a file with whole mods inside.
pub fn is_pack(file: &Path) -> bool {
    file.extension().is_some_and(|end| end.eq_ignore_ascii_case("tpack"))
}

/// Writes the mods inside `pack` to the folder `to`.
fn unpack(pack: &Path, to: &Path) -> Result<Vec<PathBuf>, String> {
    let title = pack.file_name().unwrap_or_default().to_string_lossy();
    let failed = |why: &dyn std::fmt::Display| t!("assign.cannot_be_read", title, why);
    let bytes = fs::read(pack).map_err(|error| failed(&error))?;
    let names = format::raw_file_names(&bytes).map_err(|error| failed(&error))?;
    let inside = TroveMod::read_tmod(pack, bytes, false).map_err(|error| failed(&error))?.files;
    if inside.is_empty() || inside.len() != names.len() {
        return Err(failed(&t!("assign.it_has_no_mods_inside")));
    }
    fs::create_dir_all(to).map_err(|error| failed(&error))?;
    let mut files = Vec::new();
    for (inner, mod_file) in names.iter().zip(&inside) {
        let plain = inner.rsplit(['/', '\\']).next().unwrap_or_default();
        let fits = !plain.contains(|c: char| c.is_control() || r#":*?"<>|"#.contains(c));
        let Some(plain) = name(Path::new(plain)).filter(|_| fits) else {
            return Err(failed(&t!("assign.inside_is_not_a_mod", inner)));
        };
        let file = to.join(plain);
        let data = mod_file.data().map_err(|error| failed(&error))?;
        fs::write(&file, data).map_err(|error| failed(&error))?;
        files.push(file);
    }
    Ok(files)
}

/// The mod `name` in `mods`, turned on or off.
pub fn held(mods: &Path, name: &str) -> Option<PathBuf> {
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
    let unpacked = job.game.join(".libretrv").join("packs");
    let done = mods_in(&job.files, &unpacked).and_then(|files| give(job, &files));
    let _ = fs::remove_dir_all(unpacked);
    (parted, done)
}

/// `files` with the mods of each modpack in its place, unpacked under `to`.
fn mods_in(files: &[PathBuf], to: &Path) -> Result<Vec<PathBuf>, String> {
    let mut mods = Vec::new();
    for (number, file) in files.iter().enumerate() {
        if is_pack(file) {
            mods.extend(unpack(file, &to.join(number.to_string()))?);
        } else {
            mods.push(file.clone());
        }
    }
    Ok(mods)
}

fn give(job: &Job, files: &[PathBuf]) -> Result<(), String> {
    for file in files {
        let name = name(file).ok_or(t!("assign.that_is_not_a_mod_file"))?;
        for place in &job.add {
            let mods = mods_of(&job.game, place);
            put(file, &mods, &name).map_err(|why| t!("assign.was_not_added", name, why))?;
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

pub fn put(file: &Path, mods: &Path, name: &str) -> Result<(), String> {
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
    let named = |file: &PathBuf| Some(file.file_name()?.to_string_lossy().into_owned());
    let title = match asked.files.as_slice() {
        [one] => {
            let title = name(one).or_else(|| named(one)).unwrap_or_default();
            t!("assign.who_plays_with", title = look::short(&title, 50))
        }
        many if many.iter().any(|file| is_pack(file)) => {
            many!(many.len(), "assign.who_plays_with_files", count = many.len())
        }
        many => many!(many.len(), "assign.who_plays_with_mods", count = many.len()),
    };
    let ready = !asked.working;
    let tick = |label: String, place: Whose, on: bool, free: bool| -> Part<'a> {
        let tick = checkbox(on)
            .label(label)
            .on_toggle_maybe((ready && free).then_some(move |_| Message::AssignTo(place.clone())))
            .size(18)
            .text_size(15)
            .style(look::check)
            .font(look::font());
        reach(tick, ready && free)
    };
    let shared = asked.picked.contains(&None);
    let mut places = vec![tick(t!("assign.shared_mods").into(), None, shared, true)];
    for account in app.accounts() {
        let place = Some(account.to_owned());
        let own = app.has_own_mods(account);
        let on = asked.picked.contains(&place) || (shared && !own);
        let account = app.label(account);
        let label = if own {
            account
        } else if shared {
            t!("assign.through_the_shared_mods", account)
        } else if on {
            t!("assign.which_gets_mods_of_its_own", account)
        } else {
            t!("assign.which_plays_with_the_shared_mods", account)
        };
        places.push(tick(label, place, on, own || !shared));
    }
    let places = scrollable(Column::with_children(places).spacing(10)).style(look::scroll);
    let label = match (asked.working, asked.new) {
        (true, _) => t!("assign.working"),
        (false, true) => t!("assign.add"),
        (false, false) => t!("assign.save"),
    };
    let press = (ready && !asked.picked.is_empty()).then_some(Message::Assign);
    let trouble = app.mods.trouble.as_ref().map(|why| words(why.as_str(), 14.0, look::BAD));
    let none = asked
        .picked
        .is_empty()
        .then(|| words(t!("assign.tick_at_least_one_or_go"), 14.0, look::INK_2));
    let buttons = row![plain(label, press)]
        .push(ready.then(|| link(t!("assign.back"), Message::AssignEnd)))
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
    fn a_modpack_gives_each_mod_inside() {
        let dir = tempfile::tempdir().unwrap();
        let game = dir.path().join("Game");
        let pack = |inner: &[&str]| {
            let files: Vec<_> = (0_u64..)
                .zip(inner)
                .map(|(index, path)| format::OutFile {
                    path,
                    index,
                    offset: index * 4,
                    data: b"hat!",
                    checksum: 0,
                })
                .collect();
            let file = dir.path().join("Some pack.TPACK");
            fs::write(&file, format::write_container(1, &[("title", "x")], &files).unwrap())
                .unwrap();
            file
        };
        let job = |file| Job {
            game: game.clone(),
            files: vec![file],
            part: Vec::new(),
            add: vec![None],
            remove: Vec::new(),
        };
        assert_eq!(apply(&job(pack(&["Red Hat.tmod", "up/Blue.tmod"]))).1, Ok(()));
        for name in ["Red Hat.tmod", "Blue.tmod"] {
            assert_eq!(fs::read(game.join("mods").join(name)).unwrap(), b"hat!", "{name}");
        }
        assert!(!game.join(".libretrv/packs").exists());
        assert!(apply(&job(pack(&["bad.exe"]))).1.is_err());
        assert!(!game.join("mods/bad.exe").exists());
        fs::write(dir.path().join("no.tpack"), "nothing").unwrap();
        assert!(apply(&job(dir.path().join("no.tpack"))).1.is_err());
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
