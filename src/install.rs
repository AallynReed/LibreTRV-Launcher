//! The launcher's own place, in the user's local data: no admin rights to install or update it.

use std::fs;
use std::io;
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::Command;

use crate::{VERSION, settings, update};

const NAME: &str = "LibreTRV-Launcher.exe";

/// The installed launcher's version, beside it.
const VERSION_FILE: &str = "version.txt";

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Makes the shortcuts to `TRV_EXE` on the desktop and in the Start menu.
const SHORTCUTS: &str = "$shell = New-Object -ComObject WScript.Shell
foreach ($place in 'Desktop', 'Programs') {
  $link = $shell.CreateShortcut((Join-Path ([Environment]::GetFolderPath($place)) 'LibreTRV Launcher.lnk'))
  $link.TargetPath = $env:TRV_EXE
  $link.WorkingDirectory = Split-Path $env:TRV_EXE
  $link.Save()
}";

/// Goes on in the installed launcher, put there or renewed from this one. False when this one is
/// it, or when it cannot be installed: then this one runs where it is.
pub fn settle() -> bool {
    if cfg!(debug_assertions) {
        return false;
    }
    let Ok(exe) = std::env::current_exe() else { return false };
    let own = settings::own_folder();
    let home = own.join(NAME);
    if home.canonicalize().is_ok_and(|home| exe.canonicalize().is_ok_and(|exe| exe == home)) {
        let _ = fs::write(own.join(VERSION_FILE), VERSION);
        return false;
    }
    let installed = fs::read_to_string(own.join(VERSION_FILE)).unwrap_or_default();
    if !home.is_file() || update::newer(VERSION, installed.trim()) {
        if place(&exe, &home).is_err() {
            return false;
        }
        shortcuts(&home);
    }
    let server = exe.with_file_name(settings::SERVER_FILE);
    if server.is_file() && copy(&server, &own.join(settings::SERVER_FILE)).is_err() {
        return false;
    }
    Command::new(&home).spawn().is_ok()
}

fn place(exe: &Path, home: &Path) -> io::Result<()> {
    fs::create_dir_all(home.parent().unwrap_or(home))?;
    let new = home.with_extension(format!("new{}", std::process::id()));
    copy(exe, &new)?;
    if home.is_file() { update::swap(home, &new) } else { fs::rename(&new, home) }
}

fn copy(from: &Path, to: &Path) -> io::Result<()> {
    fs::write(to, fs::read(from)?)
}

fn shortcuts(home: &Path) {
    let _ = Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", SHORTCUTS])
        .env("TRV_EXE", home)
        .creation_flags(CREATE_NO_WINDOW)
        .status();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_launcher_is_placed_and_renewed() {
        let folder = tempfile::tempdir().unwrap();
        let exe = folder.path().join("download.exe");
        let home = folder.path().join("own").join(NAME);
        for content in ["one", "two"] {
            fs::write(&exe, content).unwrap();
            place(&exe, &home).unwrap();
            assert_eq!(fs::read_to_string(&home).unwrap(), content);
        }
    }
}
