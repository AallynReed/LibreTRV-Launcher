//! The launcher's own updates, from the host of the game files: `builds/launcher.json` lists the
//! newest launcher the way a build lists its files, and names its version as the build. Its
//! `signature` is by the key whose public half this launcher was built with, so that whoever holds
//! the host cannot hand out a program of their own.

use std::fs;
use std::path::{Path, PathBuf};

use ed25519_dalek::{Signature, VerifyingKey};
use ureq::Agent;

use crate::VERSION;
use crate::files::{self, Newest};

/// The launcher that an update started is given this, and does not look for another.
const UPDATED: &str = "--updated";

/// The public key of the updates, as hex; a launcher built without one does not update itself.
const KEY: Option<&str> = option_env!("LIBRETRV_UPDATE_KEY");

/// The launcher at `base` when it is newer than this one, refused when it is not signed.
fn find(agent: &Agent, base: &str) -> Result<Option<Newest>, String> {
    if cfg!(debug_assertions) {
        return Ok(None);
    }
    let Some(key) = KEY else { return Ok(None) };
    let newest = files::launcher(agent, base).filter(|newest| newer(&newest.version, VERSION));
    match newest {
        Some(newest) if !signed(key, &newest) => {
            Err(failed(&newest.version, t!("update.the_update_is_not_signed_by")))
        }
        newest => Ok(newest),
    }
}

fn failed(version: &str, why: &str) -> String {
    t!("update.the_launcher_could_not_update_to", version, why)
}

/// The version of a newer launcher at `base`.
pub fn version(agent: &Agent, base: &str) -> Result<Option<String>, String> {
    Ok(find(agent, base)?.map(|newest| newest.version))
}

/// Puts a newer launcher in the place of this one, when `base` has one, and gives its path.
pub fn run(agent: &Agent, base: &str) -> Result<Option<PathBuf>, String> {
    let Some(newest) = find(agent, base)? else { return Ok(None) };
    let (version, file) = (&newest.version, &newest.file);
    let failed = |why: String| failed(version, &why);
    let exe = std::env::current_exe().map_err(|error| failed(error.to_string()))?;
    let new = exe.with_extension(format!("new{}", std::process::id()));
    let done = files::one(agent, base, file, &new).and_then(|()| {
        swap(&exe, &new).map_err(|error| t!("update.its_folder_cannot_be_written", error))
    });
    if done.is_err() {
        let _ = fs::remove_file(&new);
    }
    done.map(|()| Some(exe)).map_err(failed)
}

/// Whether `newest` is signed with the private half of `key`. What is signed is
/// `LibreTRV-Launcher <version> <size> <sha256>`.
fn signed(key: &str, newest: &Newest) -> bool {
    let (file, version) = (&newest.file, &newest.version);
    let text = format!("LibreTRV-Launcher {version} {} {}", file.size, file.sha256);
    let key = bytes(key).and_then(|key| VerifyingKey::from_bytes(&key).ok());
    let signature = bytes(&newest.signature).map(|bytes| Signature::from_bytes(&bytes));
    key.zip(signature).is_some_and(|(key, by)| key.verify_strict(text.as_bytes(), &by).is_ok())
}

/// The `N` bytes that `hex` writes.
fn bytes<const N: usize>(hex: &str) -> Option<[u8; N]> {
    let digits = hex.trim().as_bytes();
    if digits.len() != 2 * N || !digits.iter().all(u8::is_ascii_hexdigit) {
        return None;
    }
    let mut bytes = [0; N];
    for (byte, two) in bytes.iter_mut().zip(digits.chunks(2)) {
        *byte = u8::from_str_radix(std::str::from_utf8(two).ok()?, 16).ok()?;
    }
    Some(bytes)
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
    fn a_launcher_is_taken_only_as_signed() {
        const PUBLIC: &str = "a563297690061eb754c062833cddd53a0f5cbd9249e5cd3ff7072aeda2649c86";
        let newest = |version: &str, size| Newest {
            version: version.into(),
            file: files::FileEntry {
                path: "LibreTRV-Launcher.exe".into(),
                size,
                sha256: "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824".into(),
                changes: false,
                packed: None,
            },
            signature: concat!(
                "a80cf5135494b747130a351e8f6fe48991b0b0abd6c36c16a7ee2c71209ceac1",
                "1f7722089b457683f52b89211cffcaff52689eb650e193ae5aff815a5adcb405"
            )
            .into(),
        };
        assert!(signed(PUBLIC, &newest("2030.01.01a", 5)));
        assert!(!signed(PUBLIC, &newest("2030.01.02a", 5)));
        assert!(!signed(PUBLIC, &newest("2030.01.01a", 6)));
        assert!(!signed(&"0".repeat(64), &newest("2030.01.01a", 5)));
        let bare = Newest { signature: String::new(), ..newest("2030.01.01a", 5) };
        assert!(!signed(PUBLIC, &bare));
    }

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
