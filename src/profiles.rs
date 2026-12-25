//! Mod profiles: which mods are on, under a name. They are kept in the mods folder they are for, so
//! that they go where it goes.

use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

use crate::{assign, files};

pub const FILE: &str = "libretrv-profiles.json";

/// The longest name, in characters.
pub const LONGEST: usize = 24;
/// The most profiles of one mods folder.
const MOST: usize = 50;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Profile {
    pub name: String,
    /// The mods that are on, by [`key`].
    pub mods: BTreeSet<String>,
}

/// What a profile knows a mod by, on or off and whatever its version.
pub fn key(file: &Path) -> String {
    let name = assign::name(file).unwrap_or_default().to_lowercase();
    name.rsplit_once('.').map(|(stem, _)| stem.to_owned()).unwrap_or(name)
}

fn file(folder: &Path) -> PathBuf {
    folder.join("mods").join(FILE)
}

/// The profiles of the game in `folder`.
pub fn read(folder: &Path) -> Result<Vec<Profile>, String> {
    let file = file(folder);
    let bytes = match fs::read(&file) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        read => read.map_err(|error| t!("profiles.the_profiles_cannot_be_read", error))?,
    };
    serde_json::from_slice(&bytes).map_err(|error| {
        t!("profiles.the_profiles_in_cannot_be_read", file = file.display(), error)
    })
}

fn write(folder: &Path, profiles: &[Profile]) -> Result<(), String> {
    let write = || {
        let file = file(folder);
        let part = file.with_extension("part");
        fs::create_dir_all(folder.join("mods"))?;
        fs::write(&part, serde_json::to_vec_pretty(profiles)?)?;
        fs::rename(part, file)
    };
    write().map_err(|error: io::Error| t!("profiles.the_profiles_cannot_be_saved", error))
}

/// Keeps `mods` as `name`, in the place of a profile that had that name.
pub fn save(folder: &Path, name: &str, mods: BTreeSet<String>) -> Result<Vec<Profile>, String> {
    let name: String = name.split_whitespace().collect::<Vec<_>>().join(" ");
    if name.is_empty() || name.chars().count() > LONGEST {
        return Err(t!("profiles.a_profiles_name_has_1_to", longest = LONGEST));
    }
    let mut profiles = read(folder)?;
    profiles.retain(|one| one.name.to_lowercase() != name.to_lowercase());
    if profiles.len() >= MOST {
        return Err(t!("profiles.there_can_be_profiles_delete_one", most = MOST));
    }
    profiles.push(Profile { name, mods });
    profiles.sort_by_key(|one| one.name.to_lowercase());
    write(folder, &profiles)?;
    Ok(profiles)
}

pub fn delete(folder: &Path, name: &str) -> Result<Vec<Profile>, String> {
    let mut profiles = read(folder)?;
    profiles.retain(|one| one.name != name);
    write(folder, &profiles)?;
    Ok(profiles)
}

fn there(folder: &Path) -> BTreeSet<String> {
    let inside = fs::read_dir(folder.join("mods")).into_iter().flatten().flatten();
    inside.map(|entry| key(&entry.path())).filter(|key| !key.is_empty()).collect()
}

/// Runs `update`, one at a time; the profiles follow a mod that has another file name after it.
pub fn following<T>(
    folder: &Path,
    update: impl FnOnce() -> Result<T, String>,
) -> Result<T, String> {
    static ONE: Mutex<()> = Mutex::new(());
    let _one = files::lock(&ONE);
    let before = there(folder);
    let done = update()?;
    let after = there(folder);
    let gone: Vec<_> = before.difference(&after).collect();
    let new: Vec<_> = after.difference(&before).collect();
    if let ([gone], [new]) = (gone.as_slice(), new.as_slice()) {
        let mut profiles = read(folder)?;
        let mut changed = false;
        for profile in &mut profiles {
            if profile.mods.remove(*gone) {
                profile.mods.insert((*new).clone());
                changed = true;
            }
        }
        if changed {
            write(folder, &profiles)?;
        }
    }
    Ok(done)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(mods: &[&str]) -> BTreeSet<String> {
        mods.iter().map(|&one| one.to_owned()).collect()
    }

    #[test]
    fn a_mod_is_the_same_on_or_off() {
        for name in ["Red Hat.tmod", "red hat.zip.disabled", "a/RED HAT.tmod.disabled"] {
            assert_eq!(key(Path::new(name)), "red hat");
        }
        assert_eq!(key(Path::new("v1.2.tmod")), "v1.2");
        assert_eq!(key(Path::new(FILE)), "");
    }

    #[test]
    fn profiles_are_kept_replaced_and_deleted() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(read(dir.path()), Ok(Vec::new()));
        save(dir.path(), "Raids", set(&["hat"])).unwrap();
        save(dir.path(), " Plain  look ", set(&[])).unwrap();
        let all = save(dir.path(), "raids", set(&["cap"])).unwrap();
        let names: Vec<&str> = all.iter().map(|one| one.name.as_str()).collect();
        assert_eq!(names, ["Plain look", "raids"]);
        assert_eq!(read(dir.path()).unwrap()[1].mods, set(&["cap"]));
        assert_eq!(delete(dir.path(), "raids").unwrap().len(), 1);
        assert!(save(dir.path(), " ", set(&[])).is_err());
        assert!(save(dir.path(), &"x".repeat(LONGEST + 1), set(&[])).is_err());

        fs::write(file(dir.path()), "{").unwrap();
        assert!(save(dir.path(), "new", set(&[])).is_err());
        assert_eq!(fs::read_to_string(file(dir.path())).unwrap(), "{", "it is not written over");
    }

    #[test]
    fn a_profile_follows_a_mod_that_is_renamed() {
        let dir = tempfile::tempdir().unwrap();
        let mods = dir.path().join("mods");
        fs::create_dir(&mods).unwrap();
        fs::write(mods.join("Hat 1.tmod"), "").unwrap();
        save(dir.path(), "a", set(&["hat 1", "cap"])).unwrap();
        save(dir.path(), "b", set(&["cap"])).unwrap();
        let rename = || {
            fs::rename(mods.join("Hat 1.tmod"), mods.join("Hat 2.tmod")).unwrap();
            Ok(())
        };
        following(dir.path(), rename).unwrap();
        let all = read(dir.path()).unwrap();
        assert_eq!((&all[0].mods, &all[1].mods), (&set(&["cap", "hat 2"]), &set(&["cap"])));
    }
}
