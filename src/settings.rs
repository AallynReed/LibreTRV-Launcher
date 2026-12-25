//! What the launcher keeps between starts, and where its own files are.

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::server;

/// The file beside the launcher that holds the server's address, handed out with it.
pub const SERVER_FILE: &str = "server.txt";

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// The address typed at the first start, when there is no server file.
    pub server: Option<String>,
    pub folder: Option<PathBuf>,
    /// The name of the last sign-in. The password is never kept.
    pub name: String,
    /// The accounts whose sign-in is kept.
    pub accounts: Vec<Account>,
    /// The accounts with mods of their own (`crate::apart`).
    pub own_mods: Vec<Account>,
    /// Whether the next sign-in is kept (`crate::kept`).
    pub keep: bool,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Account {
    pub server: String,
    pub name: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            server: None,
            folder: None,
            name: String::new(),
            accounts: Vec::new(),
            own_mods: Vec::new(),
            keep: true,
        }
    }
}

/// The launcher's folder in the user's local data, which other users of the PC cannot read.
pub fn own_folder() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA").map_or_else(std::env::temp_dir, PathBuf::from);
    base.join("LibreTRV")
}

impl Settings {
    pub fn load(own: &Path) -> Self {
        let text = fs::read(own.join("launcher.json")).unwrap_or_default();
        serde_json::from_slice(&text).unwrap_or_default()
    }

    pub fn save(&self, own: &Path) -> Result<(), String> {
        let text = serde_json::to_vec_pretty(self).map_err(|error| error.to_string())?;
        fs::create_dir_all(own)
            .and_then(|()| fs::write(own.join("launcher.json"), text))
            .map_err(|error| format!("The settings could not be saved: {error}."))
    }

    /// The server's address: the server file's, else the one this launcher was built for, else the
    /// one typed.
    pub fn server(&self) -> Option<String> {
        let beside = std::env::current_exe().ok()?.with_file_name(SERVER_FILE);
        let beside = fs::read_to_string(beside).ok();
        let given = [beside.as_deref(), option_env!("LIBRETRV_SERVER"), self.server.as_deref()];
        given.into_iter().flatten().find_map(first_address)
    }

    /// The names of the accounts kept for `server`.
    pub fn accounts(&self, server: &str) -> impl Iterator<Item = &str> {
        let here = self.accounts.iter().filter(move |account| account.server == server);
        here.map(|account| account.name.as_str())
    }

    pub fn add_account(&mut self, server: &str, name: &str) {
        if !self.accounts(server).any(|kept| kept == name) {
            self.accounts.push(Account { server: server.to_owned(), name: name.to_owned() });
        }
    }

    pub fn drop_account(&mut self, server: &str, name: &str) {
        self.accounts.retain(|account| account.server != server || account.name != name);
    }

    pub fn has_own_mods(&self, server: &str, name: &str) -> bool {
        self.own_mods.iter().any(|account| account.server == server && account.name == name)
    }

    pub fn set_own_mods(&mut self, server: &str, name: &str, own: bool) {
        self.own_mods.retain(|account| account.server != server || account.name != name);
        if own {
            self.own_mods.push(Account { server: server.to_owned(), name: name.to_owned() });
        }
    }

    pub fn game_folder(&self, own: &Path) -> PathBuf {
        self.folder.clone().unwrap_or_else(|| own.join("Game"))
    }
}

/// The address on the first line that is neither empty nor a `#` comment.
fn first_address(text: &str) -> Option<String> {
    let mut lines = text.trim_start_matches('\u{feff}').lines().map(str::trim);
    let line = lines.find(|line| !line.is_empty() && !line.starts_with('#'))?;
    server::address(line).ok()
}

/// Whether `folder` may hold this launcher's game. Glyph's and Steam's own copies may not: putting
/// another version over them would break them.
pub fn may_hold_game(folder: &Path) -> Result<(), String> {
    let parts: Vec<String> = folder
        .components()
        .map(|part| part.as_os_str().to_string_lossy().to_ascii_lowercase())
        .collect();
    if parts.iter().any(|part| part == "glyph" || part == "steamapps") {
        return Err("That folder belongs to Glyph or Steam. Choose another one, so that your normal game stays as it is.".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_server_file_is_read_past_comments() {
        let text = "\u{feff}# the server\r\n\r\n  example.org \r\nother.example.org";
        assert_eq!(first_address(text).as_deref(), Some("https://example.org"));
        assert_eq!(first_address("# nothing\n"), None);
        assert_eq!(first_address("http://example.org"), None);
    }

    #[test]
    fn other_launchers_folders_are_refused() {
        let refused =
            [r"C:\Program Files (x86)\Glyph\Games\Trove\Live", r"D:\Steam\steamapps\common\Trove"];
        for folder in refused {
            assert!(may_hold_game(Path::new(folder)).is_err(), "{folder}");
        }
        assert!(may_hold_game(Path::new(r"D:\Games\Glyphs of LibreTRV")).is_ok());
    }

    #[test]
    fn settings_come_back_as_saved() {
        let dir = tempfile::tempdir().unwrap();
        let folder = Some(PathBuf::from("D:/Games/Example"));
        let mut kept =
            Settings { folder, name: "someone".into(), keep: false, ..Settings::default() };
        kept.add_account("https://example.org", "someone");
        kept.add_account("https://example.org", "someone");
        kept.add_account("https://other.example.org", "another");
        assert_eq!(kept.accounts("https://example.org").collect::<Vec<_>>(), ["someone"]);
        kept.drop_account("https://other.example.org", "someone");
        kept.drop_account("https://other.example.org", "another");
        assert_eq!(kept.accounts.len(), 1);
        kept.save(dir.path()).unwrap();
        assert!(Settings::load(dir.path()) == kept);
        fs::write(dir.path().join("launcher.json"), "{").unwrap();
        assert!(Settings::load(dir.path()) == Settings::default());
    }
}
