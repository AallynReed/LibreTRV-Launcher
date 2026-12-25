//! A game folder of an account's own: links to the shared game's files, and a `mods` folder that
//! only this account's game reads.

use std::fmt::Write as _;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

pub const FOLDERS: &str = "Accounts";
const MODS: &str = "mods";
/// The folder of a game without mods.
pub const BARE: &str = "without mods";

/// Where the game folder of the account `name` is, inside the shared `game` folder.
pub fn folder(game: &Path, name: &str) -> PathBuf {
    let mut safe = String::new();
    for c in name.chars() {
        if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.') {
            safe.push(c);
        } else {
            let _ = write!(safe, "%{:x}", u32::from(c));
        }
    }
    game.join(FOLDERS).join(safe + " game")
}

/// Brings the folder of `name` in line with the shared `game`, and returns it. A new one starts
/// with a copy of the shared mods.
pub fn prepare(game: &Path, name: &str) -> Result<PathBuf, String> {
    let own = folder(game, name);
    line_up(game, &own)
        .map_err(|error| format!("The account's own mods could not be set up: {error}."))?;
    Ok(own)
}

/// A game folder without any mods.
pub fn bare(game: &Path) -> Result<PathBuf, String> {
    let own = game.join(FOLDERS).join(BARE);
    let mods = own.join(MODS);
    let _ = fs::remove_dir_all(&mods);
    fs::create_dir_all(&mods)
        .and_then(|()| line_up(game, &own))
        .map_err(|error| format!("The game could not be set up without mods: {error}."))?;
    Ok(own)
}

fn line_up(game: &Path, own: &Path) -> io::Result<()> {
    fs::create_dir_all(own)?;
    for entry in fs::read_dir(own)? {
        let entry = entry?;
        if entry.file_name() != MODS && !game.join(entry.file_name()).exists() {
            unlink(&entry.path())?;
        }
    }
    for entry in fs::read_dir(game)? {
        let entry = entry?;
        let name = entry.file_name();
        if name == MODS || name == FOLDERS {
            continue;
        }
        let (from, to) = (entry.path(), own.join(&name));
        // A folder may be a link of the player's own.
        if from.is_dir() {
            if junction::get_target(&to).is_ok_and(|target| target == from) {
                continue;
            }
            unlink(&to)?;
            junction::create(&from, &to)?;
        } else if !same(&from, &to) {
            unlink(&to)?;
            fs::hard_link(&from, &to)?;
        }
    }
    let mods = own.join(MODS);
    if !mods.exists() {
        // Copied under another name first: a copy cut short is not taken for a whole one.
        let part = own.join("mods.part");
        let _ = fs::remove_dir_all(&part);
        copy(&game.join(MODS), &part)?;
        fs::rename(part, mods)?;
    }
    Ok(())
}

/// Removes the accounts' folders in `game`, and nothing else that is beside them.
pub fn remove_all(game: &Path) -> io::Result<()> {
    let all = game.join(FOLDERS);
    let Ok(inside) = fs::read_dir(&all) else { return Ok(()) };
    for entry in inside {
        let entry = entry?;
        let name = entry.file_name();
        if name == BARE || name.to_string_lossy().ends_with(" game") {
            unlink(&entry.path())?;
        }
    }
    let _ = fs::remove_dir(all);
    Ok(())
}

/// Removes a link, never what it leads to.
pub fn unlink(path: &Path) -> io::Result<()> {
    let Ok(about) = fs::symlink_metadata(path) else {
        return Ok(());
    };
    if about.is_symlink() {
        fs::remove_dir(path).or_else(|_| fs::remove_file(path))
    } else if about.is_dir() {
        fs::remove_dir_all(path)
    } else {
        fs::remove_file(path)
    }
}

fn same(a: &Path, b: &Path) -> bool {
    let about = |path| {
        let about = fs::metadata(path).ok()?;
        Some((about.len(), about.modified().ok()?))
    };
    about(a).is_some_and(|a| about(b) == Some(a))
}

fn copy(from: &Path, to: &Path) -> io::Result<()> {
    fs::create_dir_all(to)?;
    if !from.exists() {
        return Ok(());
    }
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let to = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy(&entry.path(), &to)?;
        } else {
            fs::copy(entry.path(), to)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_account_has_the_game_and_its_own_mods() {
        let dir = tempfile::tempdir().unwrap();
        let game = dir.path().join("Game");
        let put = |path: &str, text: &str| {
            let path = game.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        };
        put("Trove_x64.exe", "one");
        put("old.dll", "old");
        put("ui/a.swf", "a");
        put("gone/b", "b");
        put("mods/x.tmod", "x");
        put("mods/disabled/y.tmod", "y");
        let anna = prepare(&game, "anna").unwrap();
        let read = |path: &str| fs::read_to_string(anna.join(path)).ok();
        assert_eq!(read("ui/a.swf").as_deref(), Some("a"));
        assert_eq!(read("mods/disabled/y.tmod").as_deref(), Some("y"));

        fs::remove_file(anna.join("mods/x.tmod")).unwrap();
        fs::remove_file(game.join("Trove_x64.exe")).unwrap();
        put("Trove_x64.exe", "newer");
        fs::remove_file(game.join("old.dll")).unwrap();
        fs::remove_dir_all(game.join("gone")).unwrap();
        put("ui/c.swf", "c");
        assert_eq!(prepare(&game, "anna").unwrap(), anna);
        assert_eq!(read("Trove_x64.exe").as_deref(), Some("newer"));
        assert_eq!(read("ui/c.swf").as_deref(), Some("c"));
        assert!(read("mods/x.tmod").is_none() && game.join("mods/x.tmod").exists());
        assert!(!anna.join("old.dll").exists() && fs::symlink_metadata(anna.join("gone")).is_err());
        assert!(!anna.join(FOLDERS).exists());

        // A game folder that moved takes the account's folder along; its links lead to the new place.
        let moved = dir.path().join("Moved");
        fs::rename(&game, &moved).unwrap();
        let anna = prepare(&moved, "anna").unwrap();
        assert_eq!(fs::read_to_string(anna.join("ui/a.swf")).unwrap(), "a");
        assert!(moved.join("ui/a.swf").exists());
    }

    #[test]
    fn names_make_safe_folders() {
        let at = |name| folder(Path::new("g"), name).file_name().unwrap().to_owned();
        assert_eq!(at("con."), "con. game");
        assert_eq!(at("../a b"), "..%2fa%20b game");
    }
}
