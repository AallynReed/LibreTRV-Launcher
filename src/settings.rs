//! What the launcher keeps between starts, and where its own files are.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::seasons::Pick;
use crate::{files, server};

/// The file beside the launcher that holds the server's address, handed out with it.
pub const SERVER_FILE: &str = "server.txt";

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub shade: Shade,
    pub text: TextSize,
    pub theme: Pick,
    /// Where the window was.
    pub place: Option<Place>,
    /// The address typed at the first start, when there is no server file.
    pub server: Option<String>,
    pub folder: Option<PathBuf>,
    /// The name of the last sign-in. The password is never kept.
    pub name: String,
    /// The accounts whose sign-in is kept.
    pub accounts: Vec<Account>,
    /// The accounts with mods of their own (`crate::apart`).
    pub own_mods: Vec<Account>,
    /// The accounts that start together.
    pub together: Vec<Account>,
    /// Whether the next sign-in is kept (`crate::kept`).
    pub keep: bool,
    /// Whether Discord shows the server while a game runs (`crate::discord`).
    pub discord: bool,
    /// The file was there and neither it nor the copy before it could be read.
    #[serde(skip)]
    pub damaged: bool,
}

/// Whether the window is dark or light.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Shade {
    Dark,
    Light,
    /// As Windows shows its apps.
    #[default]
    #[serde(other)]
    Windows,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TextSize {
    Large,
    Larger,
    #[default]
    #[serde(other)]
    Normal,
}

impl TextSize {
    /// How much larger the window draws everything.
    pub fn factor(self) -> f32 {
        match self {
            Self::Normal => 1.0,
            Self::Large => 1.12,
            Self::Larger => 1.25,
        }
    }
}

/// A window's place and size, in the units that Windows gives for text of the normal size.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Place {
    pub at: Option<(f32, f32)>,
    pub size: (f32, f32),
    pub maximized: bool,
}

const FILE: &str = "launcher.json";
/// The settings as they were before the last change.
const BEFORE: &str = "launcher.before.json";

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Account {
    pub server: String,
    /// The login name, which the window hides.
    pub name: String,
    /// The In-Game Name, as of the last sign-in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shown: Option<String>,
}

impl Account {
    fn new(server: &str, name: &str) -> Self {
        Self { server: server.to_owned(), name: name.to_owned(), shown: None }
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            shade: Shade::default(),
            text: TextSize::default(),
            theme: Pick::default(),
            place: None,
            server: None,
            folder: None,
            name: String::new(),
            accounts: Vec::new(),
            own_mods: Vec::new(),
            together: Vec::new(),
            keep: true,
            discord: false,
            damaged: false,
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
        let read = |name| serde_json::from_slice(&fs::read(own.join(name)).ok()?).ok();
        if let Some(settings) = read(FILE) {
            return settings;
        }
        let there = own.join(FILE).exists();
        if there {
            let _ = fs::rename(own.join(FILE), own.join("launcher.damaged.json"));
        }
        read(BEFORE).unwrap_or_else(|| Self { damaged: there, ..Self::default() })
    }

    pub fn save(&self, own: &Path) -> Result<(), String> {
        let text = serde_json::to_vec_pretty(self).map_err(|error| error.to_string())?;
        let (file, new) = (own.join(FILE), own.join("launcher.new.json"));
        let write = || {
            fs::create_dir_all(own)?;
            let mut to = fs::File::create(&new)?;
            to.write_all(&text)?;
            to.sync_all()?;
            drop(to);
            if file.exists() {
                fs::copy(&file, own.join(BEFORE))?;
            }
            fs::rename(&new, &file)
        };
        write().map_err(|error| format!("The settings could not be saved: {error}."))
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
            self.accounts.push(Account::new(server, name));
        }
    }

    fn account(&self, server: &str, name: &str) -> Option<&Account> {
        self.accounts.iter().find(|account| account.server == server && account.name == name)
    }

    /// The In-Game Name of the account `name`, when it is known.
    pub fn shown(&self, server: &str, name: &str) -> Option<&str> {
        self.account(server, name)?.shown.as_deref()
    }

    pub fn set_shown(&mut self, server: &str, name: &str, shown: Option<String>) {
        for account in &mut self.accounts {
            if account.server == server && account.name == name {
                account.shown.clone_from(&shown);
            }
        }
    }

    pub fn drop_account(&mut self, server: &str, name: &str) {
        self.accounts.retain(|account| account.server != server || account.name != name);
        self.set_together(server, name, false);
    }

    pub fn has_own_mods(&self, server: &str, name: &str) -> bool {
        self.own_mods.iter().any(|account| account.server == server && account.name == name)
    }

    pub fn set_own_mods(&mut self, server: &str, name: &str, own: bool) {
        self.own_mods.retain(|account| account.server != server || account.name != name);
        if own {
            self.own_mods.push(Account::new(server, name));
        }
    }

    pub fn plays_together(&self, server: &str, name: &str) -> bool {
        self.together.iter().any(|account| account.server == server && account.name == name)
    }

    pub fn set_together(&mut self, server: &str, name: &str, together: bool) {
        self.together.retain(|account| account.server != server || account.name != name);
        if together {
            self.together.push(Account::new(server, name));
        }
    }

    /// Whether the game is in the folder that the launcher makes when none is chosen.
    pub fn default_folder(&self, own: &Path) -> bool {
        self.game_folder(own) == own.join("Game")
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

/// Whether `folder` may hold this launcher's game. Glyph's and Steam's own copies may not, nor any
/// game that the launcher did not put there: putting another version over them would break them.
pub fn may_hold_game(folder: &Path) -> Result<(), String> {
    let parts: Vec<String> = folder
        .components()
        .map(|part| part.as_os_str().to_string_lossy().to_ascii_lowercase())
        .collect();
    if parts.iter().any(|part| part == "glyph" || part == "steamapps") {
        return Err("That folder belongs to Glyph or Steam. Choose another one, so that your normal game stays as it is.".into());
    }
    if files::is_foreign(folder) {
        return Err("The launcher did not put the game in that folder, so it changes nothing there. Choose an empty folder.".into());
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
        kept.set_shown("https://example.org", "someone", Some("Hero".into()));
        assert_eq!(kept.shown("https://example.org", "someone"), Some("Hero"));
        assert_eq!(kept.shown("https://other.example.org", "someone"), None);
        kept.shade = Shade::Light;
        kept.text = TextSize::Larger;
        kept.theme = Pick::Never;
        kept.place = Some(Place { at: Some((-20.5, 7.0)), size: (900.0, 600.0), maximized: false });
        kept.save(dir.path()).unwrap();
        assert!(Settings::load(dir.path()) == kept);
        let newer: Settings =
            serde_json::from_str(r#"{"shade": "sepia", "text": "huge"}"#).unwrap();
        assert_eq!((newer.shade, newer.text), (Shade::Windows, TextSize::Normal));
        kept.save(dir.path()).unwrap();
        fs::write(dir.path().join(FILE), "{").unwrap();
        assert!(Settings::load(dir.path()) == kept, "the copy before");
        fs::write(dir.path().join(FILE), "{").unwrap();
        fs::write(dir.path().join(BEFORE), "{").unwrap();
        assert!(Settings::load(dir.path()).damaged);
        assert!(dir.path().join("launcher.damaged.json").exists());
        assert!(!Settings::load(&dir.path().join("none")).damaged);
    }
}
