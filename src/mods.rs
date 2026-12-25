//! The Mods tab: the mods in the game folder, and more of them from the sites that Better Trove
//! Tools knows. Its library does the work; here is what the tab shows and asks for.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex, PoisonError, mpsc};
use std::time::Duration;

use btt_core::ctx::{Dialog, Host};
use iced::Task;
use iced::widget::image::Handle;
use serde_json::{Value, json};

use crate::app::{self, work};
use crate::look;

const ANSWER_WITHIN: Duration = Duration::from_secs(400);
const PICTURE_MAX: u64 = 8 * 1024 * 1024;

/// How many threads fetch a page's pictures.
const PICTURE_JOBS: usize = 6;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Mine,
    Hub,
    Packs,
    Trovesaurus,
}

/// A mod in the game folder.
#[derive(Clone)]
pub struct Mine {
    pub path: String,
    pub name: String,
    pub author: String,
    pub on: bool,
    pub workshop: bool,
    pub clashes: Vec<String>,
    pub picture: Option<Handle>,
}

/// A newer version of a mod in the game folder: the mod's name on the hub, when it is from there.
#[derive(Clone)]
pub struct Newer {
    hub: Option<(String, Value)>,
}

/// A mod or a modpack on a site.
#[derive(Clone)]
pub struct Found {
    pub id: String,
    pub name: String,
    pub author: String,
    pub summary: String,
    pub downloads: i64,
    pub installed: bool,
    pub outdated: bool,
    pub link: Option<String>,
    /// How many mods a modpack has and how many variants, both 0 for a mod.
    pub mods: i64,
    pub variants: i64,
    image: String,
    pub picture: Option<Handle>,
}

/// One of a modpack's variants.
#[derive(Clone)]
pub struct Variant {
    pub name: String,
    pub label: String,
    pub mods: i64,
}

#[derive(Clone)]
pub struct Listing {
    pub mods: Vec<Found>,
    pub page: i64,
    pub pages: i64,
}

#[derive(Clone)]
pub enum Message {
    Show(Page),
    Typed(String),
    Search,
    Turn(i64),
    Toggle(String),
    Update(String),
    UpdateAll,
    Remove(String),
    Undo,
    Get(String),
    GetPack(String, Option<String>),

    Mine(Result<Vec<Mine>, String>),
    Newer(HashMap<String, Newer>),
    Found(u64, Result<Listing, String>),
    Pictures(u64, Vec<(String, Handle)>),
    Variants(String, Result<Vec<Variant>, String>),
    /// What is done, and what to say about it.
    Changed(String, Result<Option<String>, String>),
    Removed(String, String, Result<String, String>),
}

pub struct Mods {
    pub page: Page,
    pub mine: Option<Vec<Mine>>,
    pub newer: HashMap<String, Newer>,
    pub typed: String,
    pub listing: Option<Listing>,
    /// What is being worked on, by a mod's path or its id on a site.
    pub doing: HashSet<String>,
    pub trouble: Option<String>,
    /// What the last change did, when there is more to it than the list shows.
    pub said: Option<String>,
    /// The modpack whose variant is to be chosen.
    pub choosing: Option<(String, Vec<Variant>)>,
    /// The mod removed last and what brings it back.
    pub removed: Option<(String, String)>,
    searched: String,
    /// Grows with each search, so that a late answer to an earlier one is dropped.
    search: u64,
    folder: PathBuf,
}

impl Mods {
    pub fn new() -> Self {
        Self {
            page: Page::Mine,
            mine: None,
            newer: HashMap::new(),
            typed: String::new(),
            listing: None,
            doing: HashSet::new(),
            trouble: None,
            said: None,
            choosing: None,
            removed: None,
            searched: String::new(),
            search: 0,
            folder: PathBuf::new(),
        }
    }

    /// Reads the mods in `folder`, when the tab is opened.
    pub fn open(&mut self, folder: PathBuf) -> Task<app::Message> {
        if self.folder != folder {
            let page = self.page;
            *self = Self { page, search: self.search + 1, folder, ..Self::new() };
        }
        self.trouble = None;
        let found = if self.page != Page::Mine && self.listing.is_none() {
            self.find(1)
        } else {
            Task::none()
        };
        Task::batch([self.read(), found])
    }

    fn read(&self) -> Task<app::Message> {
        let folder = self.folder.clone();
        work(move || app::Message::Mods(Message::Mine(mine(&folder))))
    }

    fn find(&mut self, page: i64) -> Task<app::Message> {
        self.search += 1;
        self.listing = None;
        self.choosing = None;
        self.trouble = None;
        let (search, site) = (self.search, self.page);
        let (words, folder) = (self.searched.clone(), self.folder.clone());
        work(move || app::Message::Mods(Message::Found(search, find(site, page, &words, &folder))))
    }

    /// Runs `job` for `key` unless it already runs.
    fn change(
        &mut self,
        key: String,
        job: impl FnOnce(&Path) -> Result<Option<String>, String> + Send + 'static,
    ) -> Task<app::Message> {
        self.trouble = None;
        self.said = None;
        self.removed = None;
        if !self.doing.insert(key.clone()) {
            return Task::none();
        }
        let folder = self.folder.clone();
        work(move || app::Message::Mods(Message::Changed(key, job(&folder))))
    }

    fn update_one(&mut self, path: String) -> Task<app::Message> {
        let Some(newer) = self.newer.get(&path).cloned() else {
            return Task::none();
        };
        self.change(path.clone(), move |folder| match newer.hub {
            Some((id, branch)) => {
                quiet(&call("install_mods_hub_mod_sync", vec![json!(folder), json!(id), branch]))
            }
            None => quiet(&call("perform_mod_update", vec![json!(folder), json!(path)])),
        })
    }

    pub fn update(&mut self, message: Message) -> Task<app::Message> {
        match message {
            Message::Show(page) => {
                if self.page == page {
                    return Task::none();
                }
                self.page = page;
                self.trouble = None;
                self.typed.clear();
                self.searched.clear();
                if page != Page::Mine {
                    return self.find(1);
                }
            }
            Message::Typed(typed) => self.typed = typed,
            Message::Search => {
                self.typed.trim().clone_into(&mut self.searched);
                return self.find(1);
            }
            Message::Turn(page) => return self.find(page),
            Message::Toggle(path) => {
                return self.change(path.clone(), move |folder| {
                    quiet(&call("toggle_mod", vec![json!(folder), json!(path)]))
                });
            }
            Message::Update(path) => return self.update_one(path),
            Message::UpdateAll => {
                let paths: Vec<String> = self.newer.keys().cloned().collect();
                return Task::batch(paths.into_iter().map(|path| self.update_one(path)));
            }
            Message::Remove(path) => {
                self.trouble = None;
                self.removed = None;
                let mine = self.mine.iter().flatten().find(|mine| mine.path == path);
                let name = mine.map(|mine| mine.name.clone()).unwrap_or_default();
                if !self.doing.insert(path.clone()) {
                    return Task::none();
                }
                let folder = self.folder.clone();
                return work(move || {
                    let answer = call("delete_mod", vec![json!(folder), json!(path)]);
                    let undo = told(&answer).map(|()| text(&answer["undo_token"]));
                    app::Message::Mods(Message::Removed(path, name, undo))
                });
            }
            Message::Undo => {
                let Some((_, undo)) = self.removed.take() else {
                    return Task::none();
                };
                return self.change(undo.clone(), move |_| {
                    quiet(&call("undo_delete_mod", vec![json!(undo)]))
                });
            }
            Message::Get(id) => {
                let site = self.page;
                return self.change(id.clone(), move |folder| match site {
                    Page::Trovesaurus => quiet(&asked(
                        "install_trovesaurus_mod",
                        vec![json!(folder), json!(id)],
                        "receive_install_result",
                        &id,
                    )),
                    _ => quiet(&call(
                        "install_mods_hub_mod_sync",
                        vec![json!(folder), json!(id), Value::Null],
                    )),
                });
            }

            Message::GetPack(id, None) => {
                self.trouble = None;
                self.said = None;
                if !self.doing.insert(id.clone()) {
                    return Task::none();
                }
                return work(move || {
                    let found = variants(&id);
                    app::Message::Mods(Message::Variants(id, found))
                });
            }
            Message::GetPack(id, Some(variant)) => {
                self.choosing = None;
                return self.change(id.clone(), move |folder| pack(folder, &id, &variant));
            }
            Message::Variants(id, found) => {
                self.doing.remove(&id);
                match found {
                    Ok(found) => match found.as_slice() {
                        [only] => {
                            let variant = Some(only.name.clone());
                            return self.update(Message::GetPack(id, variant));
                        }
                        [] => self.trouble = Some("This modpack has no mods yet.".into()),
                        _ => self.choosing = Some((id, found)),
                    },
                    Err(why) => self.trouble = Some(why),
                }
            }

            Message::Mine(Ok(mine)) => {
                self.mine = Some(mine);
                let folder = self.folder.clone();
                return work(move || app::Message::Mods(Message::Newer(newer(&folder))));
            }
            Message::Mine(Err(why)) => {
                self.mine.get_or_insert_default();
                self.trouble = Some(why);
            }
            Message::Newer(newer) => self.newer = newer,
            Message::Found(search, found) if search == self.search => match found {
                Ok(listing) => {
                    let wanted: Vec<_> = listing
                        .mods
                        .iter()
                        .filter(|found| found.image.starts_with("https://"))
                        .map(|found| (found.id.clone(), found.image.clone()))
                        .collect();
                    self.listing = Some(listing);
                    let each = wanted.len().div_ceil(PICTURE_JOBS).max(1);
                    return Task::batch(wanted.chunks(each).map(|some| {
                        let some = some.to_vec();
                        work(move || app::Message::Mods(Message::Pictures(search, pictures(some))))
                    }));
                }
                Err(why) => self.trouble = Some(why),
            },
            Message::Found(..) => {}
            Message::Pictures(search, pictures) => {
                if let Some(listing) = self.listing.as_mut().filter(|_| search == self.search) {
                    for (id, picture) in pictures {
                        if let Some(found) = listing.mods.iter_mut().find(|found| found.id == id) {
                            found.picture = Some(picture);
                        }
                    }
                }
            }
            Message::Changed(key, done) => {
                self.doing.remove(&key);
                match done {
                    Ok(said) => {
                        self.said = said;
                        self.newer.remove(&key);
                        let found = self.listing.iter_mut().flat_map(|listing| &mut listing.mods);
                        for found in found.filter(|found| found.id == key) {
                            found.installed = true;
                            found.outdated = false;
                        }
                    }
                    Err(why) => self.trouble = Some(why),
                }
                return self.read();
            }
            Message::Removed(path, name, undo) => {
                self.doing.remove(&path);
                match undo {
                    Ok(undo) => self.removed = Some((name, undo)),
                    Err(why) => self.trouble = Some(why),
                }
                // What the sites show as installed is read again with the next search.
                self.listing = None;
                return self.read();
            }
        }
        Task::none()
    }
}

/// Takes the mod file `file` out of the game in `folder`; the library keeps it for an undo.
pub fn remove(folder: &Path, file: &Path) -> Result<(), String> {
    told(&call("delete_mod", vec![json!(folder), json!(file)]))
}

fn mine(folder: &Path) -> Result<Vec<Mine>, String> {
    let answer = call("get_installed_mods", vec![json!(folder), json!(false), json!(false)]);
    told(&answer)?;
    let list = btt_core::paths::get_cache_root().join("installed_mods.json");
    let read = std::fs::read(list).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok());
    let list: Value = read.ok_or("The list of mods cannot be read.")?;
    let mut mine: Vec<Mine> = items(&list["mods"])
        .iter()
        .map(|entry| Mine {
            path: text(&entry["path"]),
            name: text(&entry["name"]),
            author: text(&entry["author"]),
            on: entry["status"] == "enabled",
            workshop: entry["workshop"] == true,
            clashes: items(&entry["conflicts_with"])
                .iter()
                .filter(|other| other["enabled"] == true)
                .map(|other| text(&other["name"]))
                .collect(),
            picture: entry["image"]
                .as_str()
                .and_then(|image| btt_core::py::b64decode(image).ok())
                .and_then(|image| look::small_picture(&image)),
        })
        .collect();
    mine.sort_by_key(|entry| entry.name.to_lowercase());
    Ok(mine)
}

fn newer(folder: &Path) -> HashMap<String, Newer> {
    let answer = call("check_mod_updates", vec![json!(folder), json!(false)]);
    let paths = answer["updates"].as_object().into_iter().flatten();
    let mut newer: HashMap<_, _> =
        paths.map(|(path, _)| (path.clone(), Newer { hub: None })).collect();
    let answer = call("get_mods_hub_install_states", vec![json!(folder), json!(false)]);
    for (path, state) in answer["states"].as_object().into_iter().flatten() {
        if state["has_update"] == true {
            let hub = Some((text(&state["ref"]), state["branch"].clone()));
            newer.insert(path.clone(), Newer { hub });
        }
    }
    newer
}

fn find(site: Page, page: i64, words: &str, folder: &Path) -> Result<Listing, String> {
    static NEXT: Mutex<u64> = Mutex::new(0);
    let token = {
        let mut next = NEXT.lock().unwrap_or_else(PoisonError::into_inner);
        *next += 1;
        next.to_string()
    };
    let (name, reply, sort) = match site {
        Page::Trovesaurus => ("get_trovesaurus_mods", "receive_trovesaurus_mods", "hot"),
        Page::Packs => ("get_modpacks", "receive_modpacks", "downloads"),
        _ => ("get_mods_hub_mods", "receive_mods_hub_mods", "popular"),
    };
    let args = match site {
        Page::Packs => vec![json!(page), json!(words), json!(sort), json!(token)],
        _ => vec![
            json!(page),
            json!(words),
            json!(""),
            json!(sort),
            json!(folder),
            json!(token),
            json!(false),
        ],
    };
    let answer = asked(name, args, reply, &token);
    told(&answer)?;
    Ok(listing(&answer))
}

fn listing(answer: &Value) -> Listing {
    let id = |entry: &Value| match &entry["ref"] {
        Value::Null => text(&entry["id"]),
        name => text(name),
    };
    let packs = items(&answer["modpacks"]);
    let found = items(&answer["mods"]).iter().chain(packs).map(|entry| Found {
        id: id(entry),
        name: text(&entry["name"]),
        author: text(&entry["author"]),
        summary: text(&entry["summary"]),
        downloads: text(&entry["downloads"]).parse().unwrap_or_default(),
        installed: entry["is_installed"] == true,
        outdated: entry["needs_update"] == true,
        link: entry["page_url"].as_str().map(str::to_owned),
        mods: entry["mod_count"].as_i64().unwrap_or_default(),
        variants: entry["variant_count"].as_i64().unwrap_or_default(),
        image: text(&entry["image"]),
        picture: None,
    });
    Listing {
        mods: found.collect(),
        page: answer["page"].as_i64().unwrap_or(1),
        pages: answer["max_pages"].as_i64().unwrap_or(1),
    }
}

fn variants(id: &str) -> Result<Vec<Variant>, String> {
    let (handle, slug) = id.split_once('/').unwrap_or(("", id));
    let answer = call("get_modpack_variants", vec![json!(handle), json!(slug)]);
    told(&answer)?;
    let variant = |entry: &Value| Variant {
        name: text(&entry["name"]),
        label: text(&entry["label"]),
        mods: entry["available_count"].as_i64().unwrap_or_default(),
    };
    Ok(items(&answer["variants"]).iter().map(variant).filter(|found| found.mods > 0).collect())
}

fn pack(folder: &Path, id: &str, variant: &str) -> Result<Option<String>, String> {
    let (handle, slug) = id.split_once('/').unwrap_or(("", id));
    let args = vec![json!(folder), json!(handle), json!(slug), json!(variant)];
    let answer = call("install_modpack", args);
    told(&answer)?;
    Ok(Some(pack_said(&answer)))
}

fn pack_said(answer: &Value) -> String {
    let count = |number, one: &str| match number {
        1 => format!("1 {one}"),
        many => format!("{many} {one}s"),
    };
    let files = items(&answer["files"]).iter().filter_map(Value::as_str);
    let added = count(files.filter(|file| file.ends_with(".tmod")).count() as i64, "mod");
    match items(&answer["quarantined"]).len() as i64 {
        0 => format!("{added} installed."),
        moved => {
            let copies = count(moved, "older copy").replace("copys", "copies");
            format!("{added} installed. {copies} went to the folder mods\\disabled.")
        }
    }
}

fn pictures(wanted: Vec<(String, String)>) -> Vec<(String, Handle)> {
    let fetch = |url: &str| {
        let ask = btt_core::http::get(url).timeout(Duration::from_secs(20));
        let answer = btt_core::http::send(ask).ok().filter(|answer| answer.status() == 200)?;
        look::small_picture(&btt_core::http::read_bytes(answer, PICTURE_MAX).ok()?)
    };
    wanted.into_iter().filter_map(|(id, url)| Some((id, fetch(&url)?))).collect()
}

/// A value as words, empty for none.
fn text(value: &Value) -> String {
    match value {
        Value::Null => String::new(),
        Value::String(text) => text.clone(),
        other => other.to_string(),
    }
}

fn items(value: &Value) -> &[Value] {
    value.as_array().map(Vec::as_slice).unwrap_or_default()
}

fn told(answer: &Value) -> Result<(), String> {
    if answer["success"] == true {
        return Ok(());
    }
    let why = text(&answer["error"]);
    Err(if why.is_empty() { "That did not work.".into() } else { why })
}

/// [`told`], with nothing more to say when it worked.
fn quiet(answer: &Value) -> Result<Option<String>, String> {
    told(answer).map(|()| None)
}

fn failed(why: &str) -> Value {
    json!({ "success": false, "error": why })
}

fn call(name: &str, args: Vec<Value>) -> Value {
    static READY: LazyLock<()> = LazyLock::new(|| {
        btt_core::init(Box::new(Window), PathBuf::new(), false, None);
    });
    LazyLock::force(&READY);
    match btt_core::call(name, args) {
        Some(Ok(answer)) => answer,
        Some(Err(why)) => failed(&why),
        None => failed("The mod manager does not know how to do that."),
    }
}

type Waiting = HashMap<(String, String), mpsc::Sender<Value>>;

/// Who waits for which message of the library, by its name and what it is about.
static WAITING: LazyLock<Mutex<Waiting>> = LazyLock::new(Mutex::default);

fn waiting() -> std::sync::MutexGuard<'static, Waiting> {
    WAITING.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Calls `name`, which answers with the message `reply` about `key`.
fn asked(name: &str, args: Vec<Value>, reply: &str, key: &str) -> Value {
    let (say, hear) = mpsc::channel();
    let slot = (reply.to_owned(), key.to_owned());
    waiting().insert(slot.clone(), say);
    let begun = call(name, args);
    let answer = if begun.is_null() {
        hear.recv_timeout(ANSWER_WITHIN).unwrap_or_else(|_| failed("No answer came."))
    } else {
        begun
    };
    waiting().remove(&slot);
    answer
}

/// What the library may ask of the program around it.
struct Window;

impl Host for Window {
    fn call_js(&self, name: &str, args: Vec<Value>, _: Option<&str>) {
        let Some(answer) = args.into_iter().next() else { return };
        for about in ["request_token", "mod_id"] {
            let slot = (name.to_owned(), text(&answer[about]));
            if let Some(say) = waiting().remove(&slot) {
                let _ = say.send(answer);
                return;
            }
        }
    }

    fn page_ready(&self) -> bool {
        true
    }

    fn pick_folder(&self, _: Dialog) -> Option<PathBuf> {
        None
    }

    fn pick_file(&self, _: Dialog) -> Option<PathBuf> {
        None
    }

    fn pick_files(&self, _: Dialog) -> Vec<PathBuf> {
        Vec::new()
    }

    fn save_file(&self, _: Dialog) -> Option<PathBuf> {
        None
    }

    fn notify(&self, _: &str, _: &str) -> bool {
        false
    }

    fn notifications_available(&self) -> bool {
        false
    }

    fn set_reminders_active(&self, _: bool) {}

    fn exit_after(&self, _: f64) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_sites_read_the_same() {
        let hub = json!({ "ref": "me/hat", "name": "Hat", "downloads": 7, "needs_update": true });
        let other = json!({ "id": 12, "name": "Hat", "downloads": "7", "is_installed": true });
        let listing = listing(&json!({ "mods": [hub, other], "page": 2, "max_pages": 3 }));
        let ids: Vec<_> = listing.mods.iter().map(|found| found.id.as_str()).collect();
        assert_eq!((ids, listing.page, listing.pages), (vec!["me/hat", "12"], 2, 3));
        assert!(listing.mods.iter().all(|found| found.downloads == 7));
        assert!(listing.mods[0].outdated && listing.mods[1].installed);
    }

    #[test]
    fn a_message_reaches_the_one_who_waits() {
        let (say, hear) = mpsc::channel();
        waiting().insert(("receive_install_result".into(), "12".into()), say);
        Window.call_js("receive_install_result", vec![json!({ "mod_id": 13 })], None);
        assert!(hear.try_recv().is_err());
        Window.call_js("receive_install_result", vec![json!({ "mod_id": 12 })], None);
        assert_eq!(hear.try_recv().unwrap()["mod_id"], 12);
    }

    #[test]
    fn a_modpack_says_what_it_did() {
        let said = |files: &[&str], moved: &[&str]| {
            pack_said(&json!({ "files": files, "quarantined": moved }))
        };
        assert_eq!(said(&["a.tmod", "a.cfg"], &[]), "1 mod installed.");
        assert_eq!(
            said(&["a.tmod", "b.tmod"], &["a", "b"]),
            "2 mods installed. 2 older copies went to the folder mods\\disabled."
        );
    }

    #[test]
    fn why_it_failed_is_told() {
        assert_eq!(told(&json!({ "success": true })), Ok(()));
        assert_eq!(told(&failed("Why.")), Err("Why.".into()));
        assert!(told(&Value::Null).is_err());
    }

    /// Goes to the real sites, with `APPDATA` and `TRV_PICTURES` set to throwaway folders.
    #[test]
    #[ignore = "needs the network"]
    fn mods_come_and_go() {
        use crate::app::tests::{press, ready};
        let own = tempfile::tempdir().unwrap();
        let mut launcher = ready(own.path());
        let folder = own.path().join("Game");
        launcher.mods_open = true;
        launcher.mods.folder.clone_from(&folder);
        for (site, words, picture) in [
            (Page::Hub, "", "hub"),
            (Page::Trovesaurus, "", "trovesaurus"),
            (Page::Packs, "", "packs"),
        ] {
            let mut found = find(site, 1, words, &folder).unwrap();
            assert!(!found.mods.is_empty(), "{picture}");
            let wanted = found.mods.iter().take(6).map(|one| (one.id.clone(), one.image.clone()));
            let pictures = pictures(wanted.collect());
            println!("{picture}: {} found, {} pictures", found.mods.len(), pictures.len());
            let first = found.mods[0].id.clone();
            launcher.mods.page = site;
            launcher.mods.listing = Some(found.clone());
            let search = launcher.mods.search;
            let _ = launcher.mods.update(Message::Pictures(search, pictures));
            press(&mut launcher, "", picture);
            let done = match site {
                Page::Trovesaurus => quiet(&asked(
                    "install_trovesaurus_mod",
                    vec![json!(folder), json!(first)],
                    "receive_install_result",
                    &first,
                )),
                Page::Packs => {
                    found.mods.sort_by_key(|one| one.mods);
                    let small = &found.mods[0];
                    let variants = variants(&small.id).unwrap();
                    println!("{} has {} variants", small.name, variants.len());
                    pack(&folder, &small.id, &variants[0].name)
                }
                _ => {
                    let args = vec![json!(folder), json!(first), Value::Null];
                    quiet(&call("install_mods_hub_mod_sync", args))
                }
            };
            println!("{done:?}, {} mods", mine(&folder).unwrap().len());
            assert!(done.is_ok());
        }
        let before = mine(&folder).unwrap();
        let path = json!(before[0].path);
        told(&call("toggle_mod", vec![json!(folder), path])).unwrap();
        let after = mine(&folder).unwrap();
        assert!(before[0].on && !after[0].on && after.len() == before.len());
        let mods = folder.join("mods");
        std::fs::write(mods.join("own.tmod"), "own").unwrap();
        remove(&folder, &mods.join("own.tmod")).unwrap();
        assert!(!mods.join("own.tmod").exists());
        println!("newer: {}", newer(&folder).len());
        launcher.mods.page = Page::Mine;
        launcher.mods.mine = Some(after.clone());
        press(&mut launcher, "", "mine");
        let answer = call("delete_mod", vec![json!(folder), json!(after[0].path)]);
        told(&answer).unwrap();
        assert_eq!(mine(&folder).unwrap().len(), before.len() - 1);
        told(&call("undo_delete_mod", vec![answer["undo_token"].clone()])).unwrap();
        assert_eq!(mine(&folder).unwrap().len(), before.len());
        assert!(find(Page::Hub, 1, "radar", &folder).unwrap().mods.len() > 1);
    }
}
