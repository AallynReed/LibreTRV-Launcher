//! The launcher's own updates, from the host of the game files: `builds/launcher.json` lists the
//! newest launcher the way a build lists its files, and names its version as the build.

use std::fs;
use std::path::{Path, PathBuf};

use ureq::Agent;

use crate::{VERSION, files};

/// The launcher that an update started is given this, and does not look for another.
const UPDATED: &str = "--updated";

/// Puts a newer launcher in the place of this one, when `base` has one, and gives its path.
pub fn run(agent: &Agent, base: &str) -> Result<Option<PathBuf>, String> {
    if cfg!(debug_assertions) || just_updated() {
        return Ok(None);
    }
    let Some((version, file)) = files::launcher(agent, base) else {
        return Ok(None);
    };
    if !newer(&version, VERSION) {
        return Ok(None);
    }
    let failed = |why: String| format!("The launcher could not update to {version}. {why}");
    let exe = std::env::current_exe().map_err(|error| failed(error.to_string()))?;
    let new = exe.with_extension(format!("new{}", std::process::id()));
    let done = files::one(agent, base, &file, &new).and_then(|()| {
        swap(&exe, &new).map_err(|error| format!("Its folder cannot be written: {error}."))
    });
    if done.is_err() {
        let _ = fs::remove_file(&new);
    }
    done.map(|()| Some(exe)).map_err(failed)
}

pub fn just_updated() -> bool {
    std::env::args().any(|arg| arg == UPDATED)
}

pub fn start(exe: &Path) -> std::io::Result<()> {
    std::process::Command::new(exe).arg(UPDATED).spawn().map(drop)
}

/// Removes the launchers that updates replaced. One that still runs stays until the next start.
pub fn sweep() {
    let Ok(exe) = std::env::current_exe() else { return };
    for old in (0..OLD_MAX).map(|n| old_name(&exe, n)) {
        let _ = fs::remove_file(old);
    }
}

const OLD_MAX: u32 = 10;

fn old_name(exe: &Path, n: u32) -> PathBuf {
    exe.with_extension(format!("old{n}"))
}

/// Windows lets a running program be renamed, though not replaced.
pub fn swap(exe: &Path, new: &Path) -> std::io::Result<()> {
    let free = (0..OLD_MAX).map(|n| old_name(exe, n)).find(|old| !old.exists());
    let old = free.unwrap_or_else(|| old_name(exe, 0));
    fs::rename(exe, &old)?;
    fs::rename(new, exe).inspect_err(|_| {
        let _ = fs::rename(&old, exe);
    })
}

pub fn newer(version: &str, than: &str) -> bool {
    number(version) > number(than)
}

/// A version as something to compare: `2026.12.01a` comes before `2026.12.01`, which comes before
/// `2026.12.02a`. None for anything else.
fn number(version: &str) -> Option<([u32; 3], u8)> {
    let digits = version.trim_end_matches(|c: char| c.is_ascii_lowercase());
    let letter = match &version.as_bytes()[digits.len()..] {
        [] => u8::MAX,
        [letter] => *letter,
        _ => return None,
    };
    let parts: Vec<u32> = digits.split('.').map(str::parse).collect::<Result<_, _>>().ok()?;
    Some((parts.try_into().ok()?, letter))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_compare() {
        let order = ["2026.12.01a", "2026.12.01b", "2026.12.01", "2026.12.02a", "2027.01.01a"];
        assert!(order.windows(2).all(|two| number(two[0]) < number(two[1])));
        assert!(number(VERSION).is_some());
        assert!(["", "2026.12", "latest", "2026.12.01ab"].iter().all(|v| number(v).is_none()));
    }

    #[test]
    fn the_new_launcher_takes_the_place_of_the_old() {
        let folder = tempfile::tempdir().unwrap();
        let exe = folder.path().join("Launcher.exe");
        let new = folder.path().join("Launcher.new1");
        fs::write(&exe, "old").unwrap();
        assert!(swap(&exe, &new).is_err());
        assert_eq!(fs::read(&exe).unwrap(), b"old");
        fs::write(&new, "new").unwrap();
        swap(&exe, &new).unwrap();
        assert_eq!(fs::read(&exe).unwrap(), b"new");
        assert_eq!(fs::read(old_name(&exe, 0)).unwrap(), b"old");
    }
}
