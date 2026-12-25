//! Moving the installed game to another folder. The old folder stays whole until the new one is
//! right.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;

use crate::files::{self, Made, OWN, Progress, STOPPED};
use crate::{apart, settings};

/// In the launcher's own folder of a copy that is not whole yet.
const HALF: &str = "moving";

/// Whether the launcher put a game in `folder`.
pub fn has_game(folder: &Path) -> bool {
    folder.join(crate::play::EXE).is_file() && !files::is_foreign(folder) && !is_half(folder)
}

fn is_half(folder: &Path) -> bool {
    folder.join(OWN).join(HALF).exists()
}

/// Why the game in `from` cannot move to `to`, if it cannot.
pub fn may_move(from: &Path, to: &Path) -> Result<(), String> {
    settings::may_hold_game(to)?;
    if files::would_be_made(to).is_none() && !is_half(to) {
        return Err("To move the game, choose an empty folder.".into());
    }
    let lower = |path: &Path| {
        let whole = std::path::absolute(path).unwrap_or_else(|_| path.to_owned());
        PathBuf::from(whole.to_string_lossy().to_lowercase())
    };
    let (a, b) = (lower(from), lower(to));
    if a.starts_with(&b) || b.starts_with(&a) {
        return Err("The game cannot move into its own folder.".into());
    }
    match files::made(from) {
        Some(_) => Ok(()),
        None => match stranger(from) {
            Some(name) => Err(format!(
                "The game's folder also holds \"{name}\", which is not the launcher's, so the game cannot be moved."
            )),
            None => Ok(()),
        },
    }
}

/// Something in `folder` that belongs to neither the game nor the launcher.
fn stranger(folder: &Path) -> Option<String> {
    let first = |path: &str| path.split('/').next().unwrap_or_default().to_lowercase();
    let mut known: Vec<String> = files::fetched(folder).keys().map(|path| first(path)).collect();
    known.extend(files::last_list(folder).iter().map(|file| first(&file.path)));
    known.extend([OWN, "mods", "accounts", "trove.cfg"].map(str::to_owned));
    let inside = fs::read_dir(folder).ok()?.flatten();
    let mut names = inside.map(|entry| entry.file_name().to_string_lossy().into_owned());
    names.find(|name| !known.contains(&name.to_lowercase()))
}

/// What a game folder holds, by its path in it.
enum Thing {
    Folder(PathBuf),
    File(PathBuf, u64),
    /// A folder that is a link, and where it leads.
    Link(PathBuf, PathBuf),
}

/// Everything in `game` that a move takes along. The accounts' folders are links to the game, made
/// again when they are needed, except for their mods.
fn things(game: &Path) -> Result<Vec<Thing>, String> {
    fn walk(game: &Path, at: &Path, all: &mut Vec<Thing>) -> io::Result<()> {
        for entry in fs::read_dir(game.join(at))? {
            let entry = entry?;
            let path = at.join(entry.file_name());
            let depth = path.components().count();
            let accounts = at.starts_with(apart::FOLDERS);
            let left_out = [Path::new(OWN).join("parts"), Path::new(OWN).join("packs")];
            if left_out.contains(&path) || path == Path::new(OWN).join(HALF) {
                continue;
            }
            if accounts && (path.ends_with(apart::BARE) || (depth == 3 && !path.ends_with("mods")))
            {
                continue;
            }
            let kind = entry.file_type()?;
            if kind.is_symlink() {
                all.push(Thing::Link(path, junction::get_target(entry.path())?));
            } else if kind.is_dir() {
                all.push(Thing::Folder(path.clone()));
                walk(game, &path, all)?;
            } else {
                all.push(Thing::File(path, entry.metadata()?.len()));
            }
        }
        Ok(())
    }
    let mut all = Vec::new();
    walk(game, Path::new(""), &mut all)
        .map_err(|error| format!("The game's folder cannot be read: {error}."))?;
    Ok(all)
}

/// Moves the game from `from` to `to`, which [`may_move`] allowed. True when `from` is still there,
/// whole, for [`remove_old`] to remove.
pub fn run(from: &Path, to: &Path, progress: &Progress) -> Result<bool, String> {
    let failed = |error: io::Error| {
        match error.kind() {
        io::ErrorKind::PermissionDenied => {
            "Windows does not let the game's folder move. Close the game and every window that shows the folder, then try again.".to_owned()
        }
        _ => format!("The game was not moved: {error}."),
    }
    };
    if is_half(to) {
        clear(to).map_err(failed)?;
    }
    let made = files::would_be_made(to).ok_or("To move the game, choose an empty folder.")?;
    if made == Made::Inside {
        fs::remove_dir(to).map_err(failed)?;
    }
    let again = || {
        if made == Made::Inside {
            let _ = fs::create_dir_all(to);
        }
    };
    if let Some(above) = to.parent() {
        fs::create_dir_all(above).map_err(failed)?;
    }
    match fs::rename(from, to) {
        Ok(()) => {
            let _ = files::write_made(to, made);
            Ok(false)
        }
        Err(error) if error.kind() == io::ErrorKind::CrossesDevices => {
            again();
            copy(from, to, made, progress).map(|()| true).inspect_err(|_| {
                let _ = clear(to);
                if made == Made::Folder {
                    let _ = fs::remove_dir(to);
                }
            })
        }
        Err(error) => {
            again();
            Err(failed(error))
        }
    }
}

fn copy(from: &Path, to: &Path, made: Made, progress: &Progress) -> Result<(), String> {
    let all = things(from)?;
    let size = |thing: &Thing| if let Thing::File(_, size) = thing { *size } else { 0 };
    let total = all.iter().map(size).sum();
    files::room(to, total)?;
    progress.total.store(total, Ordering::Relaxed);
    let own = to.join(OWN);
    fs::create_dir_all(&own)
        .and_then(|()| fs::write(own.join(HALF), ""))
        .map_err(|error| files::cannot_write(&own, &error))?;
    let mut inside = Vec::new();
    for thing in &all {
        let done = match thing {
            Thing::Folder(path) => fs::create_dir_all(to.join(path)),
            Thing::Link(path, target) => {
                let target =
                    target.strip_prefix(from).map_or_else(|_| target.clone(), |rest| to.join(rest));
                junction::create(target, to.join(path))
            }
            Thing::File(path, size) => {
                inside.push((path, *size));
                Ok(())
            }
        };
        done.map_err(|error| files::cannot_write(to, &error))?;
    }
    files::each(&inside, |(path, size)| {
        if progress.stopped() {
            return Err(STOPPED.to_owned());
        }
        files::lock(&progress.file).clone_from(&path.to_string_lossy().into_owned());
        let (old, new) = (from.join(path), to.join(path));
        fs::copy(&old, &new).map_err(|error| files::cannot_write(&new, &error))?;
        let whole = files::hash_of(&old).ok().zip(files::hash_of(&new).ok());
        if whole.is_none_or(|(old, new)| old != new) {
            return Err(format!("{} was not copied right.", new.display()));
        }
        progress.done.fetch_add(*size, Ordering::Relaxed);
        Ok(())
    })?;
    files::write_made(to, made)
        .and_then(|()| fs::remove_file(own.join(HALF)))
        .map_err(|error| files::cannot_write(&own, &error))
}

/// Removes the game in `from` that [`run`] copied to `to`, unless something came to it since.
pub fn remove_old(from: &Path, to: &Path) -> Result<(), String> {
    let left = |why: &str| {
        format!("The game is moved. The old one is still in {}: {why}.", from.display())
    };
    for thing in things(from).map_err(|_| left("it cannot be read"))? {
        if let Thing::File(path, size) = thing
            && !path.starts_with(OWN)
            && fs::metadata(to.join(&path)).map(|about| about.len()).ok() != Some(size)
        {
            return Err(left(&format!("{} changed", path.display())));
        }
    }
    let made = files::made(from);
    clear(from).map_err(|error| left(&error.to_string()))?;
    if made != Some(Made::Inside) {
        let _ = fs::remove_dir(from);
    }
    Ok(())
}

/// Empties `folder`, the launcher's own part last. Links go, never what they lead to.
pub fn clear(folder: &Path) -> io::Result<()> {
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        if entry.file_name() != OWN {
            apart::unlink(&entry.path())?;
        }
    }
    apart::unlink(&folder.join(OWN))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn game(at: &Path) -> PathBuf {
        let game = at.join("Game");
        let put = |path: &str, text: &str| {
            let path = game.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        };
        files::write_made(&game, Made::Folder).unwrap();
        put(crate::play::EXE, "game");
        put("ui/a.swf", "a");
        put("mods/x.tmod", "x");
        put(".libretrv/parts/half", "half");
        let anna = apart::prepare(&game, "anna").unwrap();
        fs::write(anna.join("mods/own.tmod"), "own").unwrap();
        apart::bare(&game).unwrap();
        game
    }

    fn read(folder: &Path, path: &str) -> Option<String> {
        fs::read_to_string(folder.join(path)).ok()
    }

    #[test]
    fn a_game_moves_on_its_disk() {
        let dir = tempfile::tempdir().unwrap();
        let from = game(dir.path());
        let to = dir.path().join("a/b");
        may_move(&from, &to).unwrap();
        assert_eq!(run(&from, &to, &Progress::default()), Ok(false));
        assert!(!from.exists() && has_game(&to));
        assert_eq!(files::made(&to), Some(Made::Folder));
        let empty = dir.path().join("empty");
        fs::create_dir(&empty).unwrap();
        assert_eq!(run(&to, &empty, &Progress::default()), Ok(false));
        assert_eq!(files::made(&empty), Some(Made::Inside));
        let anna = apart::prepare(&empty, "anna").unwrap();
        assert_eq!(read(&anna, "ui/a.swf").as_deref(), Some("a"));
        assert_eq!(read(&anna, "mods/own.tmod").as_deref(), Some("own"));
    }

    #[test]
    fn a_game_is_copied_whole_before_the_old_one_goes() {
        let dir = tempfile::tempdir().unwrap();
        let from = game(dir.path());
        let outside = dir.path().join("outside");
        fs::create_dir(&outside).unwrap();
        fs::write(outside.join("keep.txt"), "keep").unwrap();
        junction::create(&outside, from.join("linked")).unwrap();
        let to = dir.path().join("To");
        let progress = Progress::default();
        copy(&from, &to, Made::Folder, &progress).unwrap();
        assert_eq!(progress.done.load(Ordering::Relaxed), progress.total.load(Ordering::Relaxed));
        assert!(has_game(&from) && has_game(&to));
        assert_eq!(read(&to, "linked/keep.txt").as_deref(), Some("keep"));
        assert!(!to.join(".libretrv/parts").exists());
        assert!(!to.join("Accounts/anna game/ui").exists(), "the game is not copied per account");
        assert!(!to.join("Accounts/without mods").exists());
        assert_eq!(read(&to, "Accounts/anna game/mods/own.tmod").as_deref(), Some("own"));

        fs::write(from.join("mods/late.tmod"), "late").unwrap();
        assert!(remove_old(&from, &to).unwrap_err().contains("late.tmod"));
        assert!(has_game(&from));
        fs::remove_file(from.join("mods/late.tmod")).unwrap();
        remove_old(&from, &to).unwrap();
        assert!(!from.exists() && outside.join("keep.txt").exists());
        assert_eq!(read(&to, "ui/a.swf").as_deref(), Some("a"));
        let anna = apart::prepare(&to, "anna").unwrap();
        assert_eq!(read(&anna, "ui/a.swf").as_deref(), Some("a"));
    }

    #[test]
    #[ignore = "needs a folder on another disk in TRV_DISK"]
    fn a_game_moves_to_another_disk() {
        let dir = tempfile::tempdir().unwrap();
        let other = tempfile::tempdir_in(std::env::var_os("TRV_DISK").unwrap()).unwrap();
        let (from, to) = (game(dir.path()), other.path().join("To"));
        assert_eq!(run(&from, &to, &Progress::default()), Ok(true));
        assert!(has_game(&from) && has_game(&to));
        remove_old(&from, &to).unwrap();
        assert!(!from.exists() && has_game(&to));
    }

    #[test]
    fn a_stopped_copy_is_no_game_and_can_begin_again() {
        let dir = tempfile::tempdir().unwrap();
        let from = game(dir.path());
        let to = dir.path().join("To");
        let progress = Progress::default();
        progress.stop.store(true, Ordering::Relaxed);
        assert_eq!(copy(&from, &to, Made::Folder, &progress), Err(STOPPED.to_owned()));
        fs::write(to.join(crate::play::EXE), "ga").unwrap();
        assert!(has_game(&from) && !has_game(&to));
        may_move(&from, &to).unwrap();
        assert_eq!(run(&from, &to, &Progress::default()), Ok(false));
        assert_eq!(read(&to, crate::play::EXE).as_deref(), Some("game"));
    }

    #[test]
    fn a_game_goes_only_where_it_may() {
        let dir = tempfile::tempdir().unwrap();
        let from = game(dir.path());
        let full = dir.path().join("full");
        fs::create_dir(&full).unwrap();
        fs::write(full.join("diary.txt"), "").unwrap();
        let no = |to: &Path| may_move(&from, to).unwrap_err();
        assert!(no(&full).contains("empty"));
        assert!(no(&from.join("inside")).contains("its own"));
        assert!(no(Path::new(r"C:\Glyph\x")).contains("Glyph"));

        fs::remove_file(from.join(".libretrv/made")).unwrap();
        fs::write(from.join(".libretrv/fetched.json"), r#"{"Trove_x64.exe":"","ui/a.swf":""}"#)
            .unwrap();
        may_move(&from, &dir.path().join("To")).unwrap();
        fs::write(from.join("diary.txt"), "").unwrap();
        assert!(no(&dir.path().join("To")).contains("diary.txt"));
    }
}
