//! What the launcher keeps between starts, and where its own files are.

use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::seasons::Pick;
use crate::texts::{self, Language};
use crate::{files, server};

/// The file beside the launcher that holds the server's address, handed out with it.
pub const SERVER_FILE: &str = "server.txt";

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub shade: Shade,
    pub text: TextSize,
    /// The language picked; none to read as Windows does.
    #[serde(deserialize_with = "texts::known")]
    pub language: Option<Language>,
    pub theme: Pick,
    /// Where the window was.
    pub place: Option<Place>,
    /// The address typed at the first start, when there is no server file.
    pub server: Option<String>,
    pub folder: Option<PathBuf>,
    /// The servers that were added beside that one, each with a game of its own.
    pub added: Vec<Added>,
    /// The address of the added server that is open; none for the first server.
    pub current: Option<String>,
    /// What the servers call themselves, by address.
    pub names: BTreeMap<String, String>,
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
    /// Whether the next build is downloaded ahead (`crate::ahead`).
    pub ahead: bool,
    /// The bug reports sent, the newest first (`crate::bug`).
    pub bugs: Vec<Sent>,
    /// The file was there and neither it nor the copy before it could be read.
    #[serde(skip)]
    pub damaged: bool,
}

/// A server beside the first one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Added {
    pub address: String,
    #[serde(default)]
    pub folder: Option<PathBuf>,
}

impl Added {
    /// The folder that the launcher makes for its game when none is chosen.
    fn default_folder(&self, own: &Path) -> PathBuf {
        let host = self.address.split_once("://").map_or(self.address.as_str(), |(_, host)| host);
        let safe = |c: char| if c.is_ascii_alphanumeric() || "-.".contains(c) { c } else { '_' };
        own.join(format!("Game {}", host.chars().map(safe).collect::<String>()))
    }

    fn game_folder(&self, own: &Path) -> PathBuf {
        self.folder.clone().unwrap_or_else(|| self.default_folder(own))
    }
}

/// A bug report that was sent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sent {
    pub server: String,
    /// With which the server says how it stands.
    pub key: String,
    /// The day it was sent.
    pub at: String,
    /// Its first words.
    pub said: String,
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
            language: None,
            theme: Pick::default(),
            place: None,
            server: None,
            folder: None,
            added: Vec::new(),
            current: None,
            names: BTreeMap::new(),
            name: String::new(),
            accounts: Vec::new(),
            own_mods: Vec::new(),
            together: Vec::new(),
            keep: true,
            discord: false,
            ahead: true,
            bugs: Vec::new(),
            damaged: false,
        }
    }
}

/// The launcher's folder in the user's local data, which other users of the PC cannot read.
pub fn own_folder() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA").map_or_else(std::env::temp_dir, PathBuf::from);
    base.join("LibreTRV")
}

/// The language picked, before the settings are loaded: a damaged file is left as it is.
pub fn language(own: &Path) -> Option<Language> {
    let read = |name| serde_json::from_slice(&fs::read(own.join(name)).ok()?).ok();
    let settings: Settings = read(FILE).or_else(|| read(BEFORE))?;
    settings.language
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
        write().map_err(|error| t!("settings.the_settings_could_not_be_saved", error))
    }

    fn now(&self) -> Option<&Added> {
        let current = self.current.as_ref()?;
        self.added.iter().find(|one| one.address == *current)
    }

    /// The address of the server that is open.
    pub fn server(&self) -> Option<String> {
        self.now().map(|one| one.address.clone()).or_else(|| self.first_server())
    }

    /// The addresses of all servers, the first one first.
    pub fn servers(&self) -> Vec<String> {
        let mut all: Vec<String> = self.first_server().into_iter().collect();
        for one in &self.added {
            if !all.contains(&one.address) {
                all.push(one.address.clone());
            }
        }
        all
    }

    /// What the window calls a server: its name, or its address until that is known.
    pub fn server_name<'a>(&'a self, address: &'a str) -> &'a str {
        let host = address.split_once("://").map_or(address, |(_, host)| host);
        self.names.get(address).map_or(host, String::as_str)
    }

    /// Opens the server at `address`, which is added when it is new.
    pub fn open_server(&mut self, address: &str) {
        self.current = None;
        if self.first_server().as_deref() == Some(address) {
            return;
        }
        if !self.added.iter().any(|one| one.address == address) {
            self.added.push(Added { address: address.to_owned(), folder: None });
        }
        self.current = Some(address.to_owned());
    }

    /// The bug reports sent to `server`.
    pub fn bugs(&self, server: &str) -> Vec<Sent> {
        self.bugs.iter().filter(|sent| sent.server == server).cloned().collect()
    }

    /// Keeps `sent` in mind and lets go of the server's oldest past `most`.
    pub fn add_bug(&mut self, sent: Sent, most: usize) {
        let server = sent.server.clone();
        self.bugs.insert(0, sent);
        let mut kept = 0;
        self.bugs.retain(|sent| {
            kept += usize::from(sent.server == server);
            sent.server != server || kept <= most
        });
    }

    pub fn drop_server(&mut self, address: &str) {
        self.bugs.retain(|sent| sent.server != address);
        self.added.retain(|one| one.address != address);
        self.names.remove(address);
        self.current.take_if(|current| current == address);
    }

    /// The first server's address: the server file's, else the one this launcher was built for, else the
    /// one typed.
    pub fn first_server(&self) -> Option<String> {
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

    /// Whether `folder` is one that the launcher makes for a game when none is chosen.
    pub fn is_default(&self, own: &Path, folder: &Path) -> bool {
        folder == own.join("Game") || self.added.iter().any(|one| one.default_folder(own) == folder)
    }

    /// Where the game of the server that is open is.
    pub fn game_folder(&self, own: &Path) -> PathBuf {
        self.now().map_or_else(|| self.first_folder(own), |one| one.game_folder(own))
    }

    fn first_folder(&self, own: &Path) -> PathBuf {
        self.folder.clone().unwrap_or_else(|| own.join("Game"))
    }

    pub fn set_folder(&mut self, folder: PathBuf) {
        let current = self.current.as_ref();
        match self.added.iter_mut().find(|one| Some(&one.address) == current) {
            Some(one) => one.folder = Some(folder),
            None => self.folder = Some(folder),
        }
    }

    /// The folders of every server's game.
    pub fn game_folders(&self, own: &Path) -> Vec<PathBuf> {
        let mut all = vec![self.first_folder(own)];
        all.extend(self.added.iter().map(|one| one.game_folder(own)));
        all
    }

    /// Whether `folder` is in the way of another server's game: two builds in one folder would
    /// break each other.
    pub fn is_taken(&self, own: &Path, folder: &Path) -> bool {
        let small = |path: &Path| PathBuf::from(path.to_string_lossy().to_lowercase());
        let (now, folder) = (small(&self.game_folder(own)), small(folder));
        let others = self.game_folders(own).into_iter().map(|one| small(&one));
        let mut others = others.filter(|one| *one != now);
        others.any(|one| one.starts_with(&folder) || folder.starts_with(&one))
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
        return Err(t!("settings.that_folder_belongs_to_glyph_or").into());
    }
    if files::is_foreign(folder) {
        return Err(t!("settings.the_launcher_did_not_put_the").into());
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
    fn each_server_has_a_game_of_its_own() {
        let own = Path::new("O");
        let mut settings =
            Settings { server: Some("https://a.example.org".into()), ..Settings::default() };
        settings.open_server("https://b.example.org:8443");
        assert_eq!(settings.server().as_deref(), Some("https://b.example.org:8443"));
        assert_eq!(settings.server_name("https://b.example.org:8443"), "b.example.org:8443");
        assert_eq!(settings.game_folder(own), own.join("Game b.example.org_8443"));
        assert!(settings.is_default(own, &settings.game_folder(own)));
        settings.set_folder("D:/B".into());
        assert_eq!((settings.game_folder(own), &settings.folder), ("D:/B".into(), &None));

        settings.open_server("https://a.example.org");
        assert_eq!(settings.servers().len(), 2, "the first one is not added again");
        assert_eq!(settings.game_folder(own), own.join("Game"));
        for (folder, taken) in [("d:/b", true), ("D:/B/x", true), ("D:/", true), ("D:/C", false)] {
            assert_eq!(settings.is_taken(own, Path::new(folder)), taken, "{folder}");
        }
        assert!(!settings.is_taken(own, &own.join("Game")), "its own");
        settings.open_server("https://b.example.org:8443");
        settings.drop_server("https://b.example.org:8443");
        assert_eq!(settings.server().as_deref(), Some("https://a.example.org"));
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
        kept.language = Some(Language::Portuguese);
        kept.place = Some(Place { at: Some((-20.5, 7.0)), size: (900.0, 600.0), maximized: false });
        kept.save(dir.path()).unwrap();
        assert!(Settings::load(dir.path()) == kept);
        let newer: Settings =
            serde_json::from_str(r#"{"shade": "sepia", "text": "huge"}"#).unwrap();
        assert_eq!((newer.shade, newer.text), (Shade::Windows, TextSize::Normal));
        let newer: Settings =
            serde_json::from_str(r#"{"language": "xx", "name": "someone"}"#).unwrap();
        assert_eq!((newer.language, newer.name.as_str()), (None, "someone"));
        kept.save(dir.path()).unwrap();
        fs::write(dir.path().join(FILE), "{").unwrap();
        assert_eq!(language(dir.path()), Some(Language::Portuguese));
        assert!(dir.path().join(FILE).exists(), "the damaged file is still there");
        assert!(Settings::load(dir.path()) == kept, "the copy before");
        fs::write(dir.path().join(FILE), "{").unwrap();
        fs::write(dir.path().join(BEFORE), "{").unwrap();
        assert!(Settings::load(dir.path()).damaged);
        assert!(dir.path().join("launcher.damaged.json").exists());
        assert!(!Settings::load(&dir.path().join("none")).damaged);
    }
}
