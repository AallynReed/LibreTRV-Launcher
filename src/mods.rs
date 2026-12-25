//! The Mods tab: the mods in the game folder, and more of them from the sites that Better Trove
//! Tools knows. Its library does the work; here is what the tab shows and asks for.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs;
use std::io::Read;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex, PoisonError, mpsc};
use std::time::{Duration, SystemTime};

use btt_core::ctx::{Dialog, Host};
use btt_core::modfile::TroveMod;
use iced::Task;
use iced::widget::image::Handle;
use serde_json::{Value, json};

use crate::app::{self, work};
use crate::profiles::{self, Profile};
use crate::rules::{self, Broken, Rule};
use crate::share::{self, Share};
use crate::{assign, files, look};

const ANSWER_WITHIN: Duration = Duration::from_secs(400);
const PICTURE_MAX: u64 = 8 * 1024 * 1024;

/// How many threads fetch a page's pictures.
const PICTURE_JOBS: usize = 6;

/// The longest header of a mod file that is read for its categories.
const HEADER_MAX: u64 = 4 * 1024 * 1024;

/// What is being worked on when it is every mod that is shown.
const ALL: &str = "all";

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Mine,
    Hub,
    Packs,
    Trovesaurus,
}

impl Page {
    /// What the site sorts by, the first one unless another is picked: the words, and its name for
    /// them.
    pub fn sorts(self) -> Vec<(&'static str, &'static str)> {
        match self {
            Self::Mine => Vec::new(),
            Self::Hub => vec![
                (t!("mods.popular"), "popular"),
                (t!("mods.downloads"), "downloads"),
                (t!("mods.updated"), "recent"),
                (t!("mods.new"), "new"),
                (t!("mods.name"), "title"),
            ],
            Self::Packs => vec![
                (t!("mods.downloads"), "downloads"),
                (t!("mods.updated"), "recent"),
                (t!("mods.new"), "new"),
                (t!("mods.name"), "title"),
            ],
            Self::Trovesaurus => vec![
                (t!("mods.popular"), "hot"),
                (t!("mods.downloads"), "downloads_desc"),
                (t!("mods.likes"), "likes_desc"),
                (t!("mods.new"), "date_desc"),
            ],
        }
    }
}

/// How the mods in the game folder are sorted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sort {
    Name,
    Author,
    Newest,
}

/// A mod in the game folder.
#[derive(Clone)]
pub struct Mine {
    pub path: String,
    pub name: String,
    pub author: String,
    pub on: bool,
    pub workshop: bool,
    /// It stays at its version.
    pub locked: bool,
    pub categories: Vec<String>,
    /// When the file was last written.
    pub changed: Option<SystemTime>,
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
    pub image: String,
    pub picture: Option<Handle>,
}

/// One of a modpack's variants.
#[derive(Clone)]
pub struct Variant {
    pub name: String,
    pub label: String,
    pub mods: i64,
    pub titles: Vec<String>,
}

#[derive(Clone)]
pub struct Listing {
    pub mods: Vec<Found>,
    /// The categories that the site has.
    pub categories: Vec<String>,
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
    /// Turns every mod that is shown on or off.
    All(bool),
    Lock(String, bool),
    Sort(Sort),
    Category(Option<String>),
    SiteSort(&'static str),
    Update(String),
    UpdateAll,
    Remove(String),
    Undo,
    /// The name typed for a new profile.
    Naming(String),
    SaveProfile,
    Profile(String),
    DeleteProfile(String),
    Share(share::Message),
    Get(String),
    GetPack(String, Option<String>),

    /// What was read or done in a game folder, which may not be the one that is shown any more.
    Of(PathBuf, Box<Message>),
    Mine(Result<Vec<Mine>, String>),
    Profiles(Result<Vec<Profile>, String>),
    Broken(Vec<Broken>, Option<String>),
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
    pub profiles: Vec<Profile>,
    pub naming: String,
    pub share: Option<Share>,
    /// What the server does not allow.
    pub rules: Arc<Vec<Rule>>,
    /// Why a mod is not allowed, by its path.
    pub broken: HashMap<String, String>,
    pub sort: Sort,
    /// The category that is shown of the page, all without one.
    pub category: Option<String>,
    /// What the page's site sorts by.
    pub site_sort: &'static str,
    pub site_categories: Vec<String>,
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
            profiles: Vec::new(),
            naming: String::new(),
            share: None,
            rules: Arc::default(),
            broken: HashMap::new(),
            sort: Sort::Name,
            category: None,
            site_sort: "",
            site_categories: Vec::new(),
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
            let (page, sort, site_sort) = (self.page, self.sort, self.site_sort);
            let search = self.search + 1;
            let rules = Arc::clone(&self.rules);
            *self = Self { page, sort, site_sort, search, folder, rules, ..Self::new() };
        }
        self.trouble = None;
        let found = if self.page != Page::Mine && self.listing.is_none() {
            self.find(1)
        } else {
            Task::none()
        };
        Task::batch([self.read(), found])
    }

    /// Forgets everything; what is still on its way for a search is not taken for the next one.
    pub fn leave(&mut self) {
        *self = Self { search: self.search + 1, ..Self::new() };
    }

    pub fn busy(&self) -> bool {
        !self.doing.is_empty() || self.share.as_ref().is_some_and(|share| share.working)
    }

    pub fn folder(&self) -> &Path {
        &self.folder
    }

    fn read(&self) -> Task<app::Message> {
        let folder = self.folder.clone();
        let own = folder.clone();
        Task::batch([
            work(move || of(&folder, Message::Mine(mine(&folder)))),
            work(move || of(&own, Message::Profiles(profiles::read(&own)))),
        ])
    }

    /// The mods that are on, as a profile names them.
    fn on(&self) -> BTreeSet<String> {
        let on = self.mine.iter().flatten().filter(|entry| entry.on);
        on.map(|entry| profiles::key(Path::new(&entry.path))).collect()
    }

    /// The profile whose mods are the ones that are on.
    pub fn profile(&self) -> Option<&Profile> {
        let on = self.on();
        self.profiles.iter().find(|profile| self.has(profile) == on)
    }

    /// The mods of `profile` that are in the game.
    fn has(&self, profile: &Profile) -> BTreeSet<String> {
        let mine = self.mine.iter().flatten();
        let mine: BTreeSet<_> = mine.map(|entry| profiles::key(Path::new(&entry.path))).collect();
        profile.mods.intersection(&mine).cloned().collect()
    }

    /// Turns on the mods of the profile `name`, and off every other.
    fn switch(&mut self, name: &str) -> Task<app::Message> {
        let found = self.profiles.iter().find(|profile| profile.name == name).cloned();
        let Some(profile) = found.filter(|_| self.doing.is_empty()) else {
            return Task::none();
        };
        let (on, off) = self.to_switch(&profile);
        let has = self.has(&profile);
        let gone: Vec<String> = profile.mods.difference(&has).cloned().collect();
        self.change_all(move |folder| {
            // Off first: two mods may change the same files.
            let off = turn(folder, &off, false);
            turn(folder, &on, true).and(off)?;
            let gone = gone.join(", ");
            Ok((!gone.is_empty()).then(|| t!("mods.not_in_the_game_so_left", gone)))
        })
    }

    /// The paths of the mods to turn on, and of those to turn off, for `profile`.
    fn to_switch(&self, profile: &Profile) -> (Vec<String>, Vec<String>) {
        let wanted = |entry: &&Mine| {
            profile.mods.contains(&profiles::key(Path::new(&entry.path)))
                && !self.broken.contains_key(&entry.path)
        };
        let (on, off): (Vec<&Mine>, Vec<&Mine>) = self.mine.iter().flatten().partition(wanted);
        let paths = |some: Vec<&Mine>, on: bool| -> Vec<String> {
            let other = some.into_iter().filter(|entry| entry.on != on);
            other.map(|entry| entry.path.clone()).collect()
        };
        (paths(on, true), paths(off, false))
    }

    fn find(&mut self, page: i64) -> Task<app::Message> {
        self.search += 1;
        self.listing = None;
        self.choosing = None;
        self.trouble = None;
        let (search, site) = (self.search, self.page);
        let asked = Asked {
            page,
            words: self.searched.clone(),
            sort: self.site_sort,
            category: self.category.clone().unwrap_or_default(),
        };
        let folder = self.folder.clone();
        work(move || app::Message::Mods(Message::Found(search, find(site, &asked, &folder))))
    }

    /// The categories to pick from on the page that is open.
    pub fn categories(&self) -> Vec<&str> {
        if self.page != Page::Mine {
            return self.site_categories.iter().map(String::as_str).collect();
        }
        let mut all = BTreeMap::new();
        for name in self.mine.iter().flatten().flat_map(|entry| &entry.categories) {
            all.entry(name.to_lowercase()).or_insert(name.as_str());
        }
        all.into_values().collect()
    }

    /// The mods in the game folder that are to be seen, as they are sorted.
    pub fn shown(&self) -> Vec<&Mine> {
        let fits = |entry: &&Mine| {
            self.category.as_ref().is_none_or(|category| {
                entry.categories.iter().any(|one| one.eq_ignore_ascii_case(category))
            })
        };
        let mut shown: Vec<&Mine> = self.mine.iter().flatten().filter(fits).collect();
        match self.sort {
            // As they were read.
            Sort::Name => {}
            Sort::Author => shown.sort_by_key(|entry| entry.author.to_lowercase()),
            Sort::Newest => shown.sort_by_key(|entry| std::cmp::Reverse(entry.changed)),
        }
        shown
    }

    /// Whether the mod with this path or id is being worked on.
    pub fn is_busy(&self, key: &str) -> bool {
        self.doing.contains(key) || self.doing.contains(ALL)
    }

    /// The mods that are shown and that turning all of them on or off would change.
    pub fn to_turn(&self, on: bool) -> Vec<String> {
        let other = self.shown().into_iter().filter(|entry| entry.on != on);
        let other = other.filter(|entry| !on || !self.broken.contains_key(&entry.path));
        other.map(|entry| entry.path.clone()).collect()
    }

    /// Turns the mods with these paths on or off.
    pub fn turn(&mut self, paths: Vec<String>, on: bool) -> Task<app::Message> {
        if paths.is_empty() || !self.doing.is_empty() {
            return Task::none();
        }
        self.change_all(move |folder| turn(folder, &paths, on).map(|()| None))
    }

    fn locked(&self) -> Vec<PathBuf> {
        let locked = self.mine.iter().flatten().filter(|entry| entry.locked);
        locked.map(|entry| PathBuf::from(&entry.path)).collect()
    }

    /// Runs `job`, which may change any mod.
    pub fn change_all(
        &mut self,
        job: impl FnOnce(&Path) -> Result<Option<String>, String> + Send + 'static,
    ) -> Task<app::Message> {
        self.change(ALL.into(), job)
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
        work(move || {
            // Without an answer the mods would stay as being worked on.
            let done = catch_unwind(AssertUnwindSafe(|| job(&folder)));
            let done = done.unwrap_or_else(|_| Err(t!("mods.that_stopped_halfway").into()));
            of(&folder, Message::Changed(key, done))
        })
    }

    fn update_one(&mut self, path: String) -> Task<app::Message> {
        let Some(newer) = self.newer.get(&path).cloned() else {
            return Task::none();
        };
        self.change(path.clone(), move |folder| {
            profiles::following(folder, || match newer.hub {
                Some((id, branch)) => {
                    let args = vec![json!(folder), json!(id), branch];
                    quiet(&call("install_mods_hub_mod_sync", args))
                }
                None => quiet(&call("perform_mod_update", vec![json!(folder), json!(path)])),
            })
        })
    }

    pub fn update(&mut self, message: Message) -> Task<app::Message> {
        match message {
            Message::Of(folder, message) => {
                if folder == self.folder {
                    return self.update(*message);
                }
                if let Message::Changed(_, Err(why)) | Message::Removed(_, _, Err(why)) = *message {
                    self.trouble = Some(why);
                }
            }
            Message::Show(page) => {
                if self.page == page {
                    return Task::none();
                }
                self.page = page;
                self.trouble = None;
                self.typed.clear();
                self.searched.clear();
                self.category = None;
                self.site_categories.clear();
                self.site_sort = page.sorts().first().map_or("", |(_, name)| name);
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
                let on = self.mine.iter().flatten().any(|entry| entry.path == path && entry.on);
                if !on && self.broken.contains_key(&path) {
                    return Task::none();
                }
                return self.change(path.clone(), move |folder| {
                    quiet(&call("toggle_mod", vec![json!(folder), json!(path)]))
                });
            }
            Message::All(on) => {
                let paths = self.to_turn(on);
                return self.turn(paths, on);
            }
            Message::Lock(path, lock) => {
                return self.change(path.clone(), move |folder| {
                    let args = vec![json!(folder), json!(path), json!(lock)];
                    quiet(&call("set_mod_update_lock", args))
                });
            }
            Message::Sort(sort) => self.sort = sort,
            Message::Category(category) => {
                self.category = category;
                if self.page != Page::Mine {
                    return self.find(1);
                }
            }
            Message::SiteSort(sort) => {
                self.site_sort = sort;
                return self.find(1);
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
                    of(&folder, Message::Removed(path, name, undo))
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
            Message::Naming(name) => {
                self.naming = name.chars().take(profiles::LONGEST).collect();
            }
            Message::SaveProfile => {
                let saved = profiles::save(&self.folder, &self.naming, self.on());
                if saved.is_ok() {
                    self.naming.clear();
                    self.trouble = None;
                }
                return self.update(Message::Profiles(saved));
            }
            Message::Profile(name) => return self.switch(&name),
            Message::DeleteProfile(name) => {
                let left = profiles::delete(&self.folder, &name);
                return self.update(Message::Profiles(left));
            }
            Message::Share(message) => return share::update(self, message),
            Message::Get(id) => {
                let (site, locked) = (self.page, self.locked());
                return self.change(id.clone(), move |folder| match site {
                    Page::Trovesaurus => keeping(folder, &locked, || {
                        quiet(&asked(
                            "install_trovesaurus_mod",
                            vec![json!(folder), json!(id)],
                            "receive_install_result",
                            &id,
                        ))
                    }),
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
                return self.change(id.clone(), move |folder| {
                    if cfg!(test) {
                        return Ok(None);
                    }
                    // Read again: the list may not be there yet when a link asks.
                    let mut locked = mine(folder)?;
                    locked.retain(|one| one.locked);
                    let locked: Vec<_> =
                        locked.iter().map(|one| PathBuf::from(&one.path)).collect();
                    keeping(folder, &locked, || pack(folder, &id, &variant))
                });
            }
            Message::Variants(id, found) => {
                self.doing.remove(&id);
                match found {
                    Ok(found) => match found.as_slice() {
                        [only] => {
                            let variant = Some(only.name.clone());
                            return self.update(Message::GetPack(id, variant));
                        }
                        [] => self.trouble = Some(t!("mods.this_modpack_has_no_mods_yet").into()),
                        _ => self.choosing = Some((id, found)),
                    },
                    Err(why) => self.trouble = Some(why),
                }
            }

            Message::Mine(Ok(mine)) => {
                self.mine = Some(mine);
                let there = |category: &String| {
                    self.categories().iter().any(|one| one.eq_ignore_ascii_case(category))
                };
                if self.page == Page::Mine && !self.category.as_ref().is_some_and(there) {
                    self.category = None;
                }
                let (folder, locked) = (self.folder.clone(), self.locked());
                let newer = work(move || of(&folder, Message::Newer(newer(&folder, &locked))));
                self.broken.clear();
                if self.rules.is_empty() {
                    return newer;
                }
                let rules = Arc::clone(&self.rules);
                let files = self.mine.iter().flatten().map(|entry| PathBuf::from(&entry.path));
                let files: Vec<PathBuf> = files.collect();
                let folder = self.folder.clone();
                let broken = work(move || {
                    let (broken, trouble) = rules::broken(&rules, &files);
                    of(&folder, Message::Broken(broken, trouble))
                });
                return Task::batch([newer, broken]);
            }
            Message::Mine(Err(why)) => {
                self.mine.get_or_insert_default();
                self.trouble = Some(why);
            }
            Message::Broken(broken, trouble) => {
                let broken = broken.into_iter().map(|one| {
                    let why = match one.why.as_str() {
                        "" => t!("mods.not_allowed_on_this_server").to_owned(),
                        why => t!("mods.not_allowed_on_this_server_why", why),
                    };
                    (one.file.display().to_string(), why)
                });
                self.broken = broken.collect();
                if let Some(why) = trouble {
                    self.trouble = Some(t!("mods.not_every_rule_of_the_server", why));
                }
            }
            Message::Profiles(Ok(profiles)) => self.profiles = profiles,
            Message::Profiles(Err(why)) => self.trouble = Some(why),
            Message::Newer(newer) => self.newer = newer,
            Message::Found(search, found) if search == self.search => match found {
                Ok(mut listing) => {
                    self.site_categories = std::mem::take(&mut listing.categories);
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

fn of(folder: &Path, message: Message) -> app::Message {
    app::Message::Mods(Message::Of(folder.to_owned(), Box::new(message)))
}

/// Takes the mod file `file` out of the game in `folder`; the library keeps it for an undo.
pub fn remove(folder: &Path, file: &Path) -> Result<(), String> {
    told(&call("delete_mod", vec![json!(folder), json!(file)]))
}

pub fn mine(folder: &Path) -> Result<Vec<Mine>, String> {
    // The library writes every folder's list to the same file.
    static ONE: Mutex<()> = Mutex::new(());
    let _one = files::lock(&ONE);
    let answer = call("get_installed_mods", vec![json!(folder), json!(false), json!(false)]);
    told(&answer)?;
    let list = btt_core::paths::get_cache_root().join("installed_mods.json");
    let read = std::fs::read(list).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok());
    let list: Value = read.ok_or(t!("mods.the_list_of_mods_cannot_be"))?;
    let mut mine: Vec<Mine> = items(&list["mods"])
        .iter()
        .map(|entry| Mine {
            path: text(&entry["path"]),
            name: text(&entry["name"]),
            author: text(&entry["author"]),
            on: entry["status"] == "enabled",
            workshop: entry["workshop"] == true,
            locked: entry["locked"] == true,
            categories: categories(Path::new(&text(&entry["path"]))),
            changed: fs::metadata(text(&entry["path"])).and_then(|about| about.modified()).ok(),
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

/// The categories that a mod file names itself; none for a `.zip`, which has no place for them.
fn categories(file: &Path) -> Vec<String> {
    let read = || {
        let mut from = fs::File::open(file).ok()?;
        let mut size = [0; 8];
        from.read_exact(&mut size).ok()?;
        let rest = u64::from_le_bytes(size).checked_sub(8).filter(|rest| *rest < HEADER_MAX)?;
        let mut header = size.to_vec();
        from.take(rest).read_to_end(&mut header).ok()?;
        TroveMod::read_tmod(file, header, true).ok()
    };
    let is_mod = assign::name(file).is_some_and(|name| name.to_lowercase().ends_with(".tmod"));
    let all = if is_mod { read().map(|one| one.tags()).unwrap_or_default() } else { Vec::new() };
    all.iter().take(10).map(|name| look::short(name, 24)).collect()
}

/// The categories that `site` has.
fn site_categories(site: Page) -> Vec<String> {
    match site {
        Page::Hub => {
            let answer = call("get_mods_hub_categories", Vec::new());
            items(&answer["categories"]).iter().map(|entry| text(&entry["name"])).collect()
        }
        Page::Trovesaurus => {
            let list = btt_core::paths::get_cache_root().join("mods_all.json");
            let read = fs::read(list).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok());
            kinds(&read.unwrap_or(Value::Null)["data"])
        }
        _ => Vec::new(),
    }
}

/// The kinds of the mods in Trovesaurus' list.
fn kinds(list: &Value) -> Vec<String> {
    let mut all = BTreeMap::new();
    let each: Box<dyn Iterator<Item = &Value>> = match list {
        Value::Object(list) => Box::new(list.values()),
        list => Box::new(items(list).iter()),
    };
    for entry in each {
        let kind = look::short(&text(&entry["type"]), 24);
        if !kind.is_empty() {
            all.entry(kind.to_lowercase()).or_insert(kind);
        }
    }
    all.into_values().take(40).collect()
}

/// Turns the mods with these paths on or off; which ones could not be, when some could not.
pub fn turn(folder: &Path, paths: &[String], on: bool) -> Result<(), String> {
    if paths.is_empty() {
        return Ok(());
    }
    let answer = call("set_mods_enabled", vec![json!(folder), json!(paths), json!(on)]);
    told(&answer)?;
    turned(&answer, on)
}

fn turned(answer: &Value, on: bool) -> Result<(), String> {
    let failed = items(&answer["failed"]).iter().map(|entry| {
        let name = assign::name(Path::new(&text(&entry["path"]))).unwrap_or_default();
        let why = text(&entry["error"]);
        if on {
            t!("mods.could_not_be_turned_on", name, why)
        } else {
            t!("mods.could_not_be_turned_off", name, why)
        }
    });
    let failed: Vec<String> = failed.collect();
    if failed.is_empty() { Ok(()) } else { Err(failed.join(" ")) }
}

/// Runs `job` and puts back every one of the `locked` files that it changed.
fn keeping(
    folder: &Path,
    locked: &[PathBuf],
    job: impl FnOnce() -> Result<Option<String>, String>,
) -> Result<Option<String>, String> {
    static NEXT: Mutex<u64> = Mutex::new(0);
    if locked.is_empty() {
        return job();
    }
    let number = {
        let mut next = files::lock(&NEXT);
        *next += 1;
        *next
    };
    let safe = folder.join(files::OWN).join(format!("locked-{number}"));
    let failed = |error: std::io::Error| t!("mods.the_locked_mods_could_not_be", error);
    let _ = fs::remove_dir_all(&safe);
    fs::create_dir_all(&safe).map_err(failed)?;
    let kept = |number: usize| safe.join(number.to_string());
    for (number, file) in locked.iter().enumerate() {
        fs::copy(file, kept(number)).map_err(failed)?;
    }
    let done = job();
    let mut stayed = Vec::new();
    for (number, file) in locked.iter().enumerate() {
        let same = fs::read(file).ok() == fs::read(kept(number)).ok();
        if !same {
            fs::copy(kept(number), file).map_err(failed)?;
            stayed.push(assign::name(file).unwrap_or_default());
        }
    }
    let _ = fs::remove_dir_all(safe);
    let said = done?;
    if stayed.is_empty() {
        return Ok(said);
    }
    let stay = t!("mods.locked_so_not_changed", stayed = stayed.join(", "));
    Ok(Some(said.map_or_else(|| stay.clone(), |said| format!("{said} {stay}"))))
}

/// Takes the locks of the mods along when the game moves from one folder to another.
pub fn moved(from: &Path, to: &Path) -> Result<(), String> {
    let file = btt_core::paths::get_app_data_dir().join("mod_locks.json");
    let Ok(bytes) = fs::read(&file) else { return Ok(()) };
    let failed = |why: &dyn std::fmt::Display| t!("mods.the_locks_of_the_mods_are", why);
    let locks: Value = serde_json::from_slice(&bytes).map_err(|error| failed(&error))?;
    let locks = serde_json::to_vec_pretty(&moved_locks(locks, from, to));
    fs::write(file, locks.map_err(|error| failed(&error))?).map_err(|error| failed(&error))
}

/// `locks`, which are by game folder, with those of `from` and the folders in it now under `to`.
fn moved_locks(locks: Value, from: &Path, to: &Path) -> Value {
    let small = |path: &Path| path.display().to_string().to_lowercase();
    let (from, to) = (small(from), small(to));
    let Value::Object(locks) = locks else { return locks };
    let moved = locks.into_iter().map(|(folder, names)| {
        let inside = folder.strip_prefix(&from);
        match inside.filter(|rest| rest.is_empty() || rest.starts_with(['\\', '/'])) {
            Some(rest) => (format!("{to}{rest}"), names),
            None => (folder, names),
        }
    });
    Value::Object(moved.collect())
}

fn newer(folder: &Path, locked: &[PathBuf]) -> HashMap<String, Newer> {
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
    newer.retain(|path, _| !locked.iter().any(|file| file == Path::new(path)));
    newer
}

/// What is asked of a site.
struct Asked {
    page: i64,
    words: String,
    sort: &'static str,
    category: String,
}

fn find(site: Page, want: &Asked, folder: &Path) -> Result<Listing, String> {
    static NEXT: Mutex<u64> = Mutex::new(0);
    let token = {
        let mut next = NEXT.lock().unwrap_or_else(PoisonError::into_inner);
        *next += 1;
        next.to_string()
    };
    let (name, reply) = match site {
        Page::Trovesaurus => ("get_trovesaurus_mods", "receive_trovesaurus_mods"),
        Page::Packs => ("get_modpacks", "receive_modpacks"),
        _ => ("get_mods_hub_mods", "receive_mods_hub_mods"),
    };
    let Asked { page, words, sort, category } = want;
    let args = match site {
        Page::Packs => vec![json!(page), json!(words), json!(sort), json!(token)],
        _ => vec![
            json!(page),
            json!(words),
            json!(category),
            json!(sort),
            json!(folder),
            json!(token),
            json!(false),
        ],
    };
    let answer = asked(name, args, reply, &token);
    told(&answer)?;
    Ok(Listing { categories: site_categories(site), ..listing(&answer) })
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
        categories: Vec::new(),
        page: answer["page"].as_i64().unwrap_or(1),
        pages: answer["max_pages"].as_i64().unwrap_or(1),
    }
}

pub fn variants(id: &str) -> Result<Vec<Variant>, String> {
    let (handle, slug) = id.split_once('/').unwrap_or(("", id));
    let answer = call("get_modpack_variants", vec![json!(handle), json!(slug)]);
    told(&answer)?;
    let variant = |entry: &Value| Variant {
        name: text(&entry["name"]),
        label: text(&entry["label"]),
        mods: entry["available_count"].as_i64().unwrap_or_default(),
        titles: items(&entry["mods"])
            .iter()
            .filter(|one| one["available"] == true)
            .map(|one| look::short(&text(&one["title"]), 60))
            .collect(),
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
    let files = items(&answer["files"]).iter().filter_map(Value::as_str);
    let count = files.filter(|file| file.ends_with(".tmod")).count();
    let added = many!(count, "mods.pack_installed", count);
    match items(&answer["quarantined"]).len() {
        0 => added,
        count => added + " " + &many!(count, "mods.older_copies", count),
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
    Err(if why.is_empty() { t!("mods.that_did_not_work").into() } else { why })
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
        None => failed(t!("mods.the_mod_manager_does_not_know")),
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
        hear.recv_timeout(ANSWER_WITHIN).unwrap_or_else(|_| failed(t!("mods.no_answer_came")))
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
pub mod tests {
    use super::*;

    pub fn a_newer() -> Newer {
        Newer { hub: None }
    }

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

    /// A mod of the game folder as the tab has it.
    pub fn one(name: &str, author: &str, categories: &[&str]) -> Mine {
        Mine {
            path: format!("{name}.tmod"),
            name: name.into(),
            author: author.into(),
            on: true,
            workshop: false,
            locked: false,
            categories: categories.iter().map(|&one| one.into()).collect(),
            changed: None,
            clashes: Vec::new(),
            picture: None,
        }
    }

    #[test]
    fn mods_are_sorted_and_picked_by_category() {
        let day = |number| SystemTime::UNIX_EPOCH.checked_add(Duration::from_secs(number));
        let mut mods = Mods::new();
        mods.mine = Some(vec![
            Mine { changed: day(2), ..one("Axe", "Zed", &["Costumes"]) },
            Mine { changed: day(3), on: false, ..one("Bow", "amy", &["GUI", "costumes"]) },
            Mine { changed: day(1), ..one("Cap", "Bob", &[]) },
        ]);
        let names = |mods: &Mods| -> Vec<String> {
            mods.shown().into_iter().map(|entry| entry.name.clone()).collect()
        };
        assert_eq!((mods.categories(), names(&mods).len()), (vec!["Costumes", "GUI"], 3));
        let _ = mods.update(Message::Sort(Sort::Author));
        assert_eq!(names(&mods), ["Bow", "Cap", "Axe"]);
        let _ = mods.update(Message::Sort(Sort::Newest));
        assert_eq!(names(&mods), ["Bow", "Axe", "Cap"]);
        let _ = mods.update(Message::Category(Some("Costumes".into())));
        assert_eq!(names(&mods), ["Bow", "Axe"]);
        assert_eq!(mods.to_turn(true), ["Bow.tmod"]);
        assert_eq!(mods.to_turn(false), ["Axe.tmod"], "Cap is not shown");
    }

    #[test]
    fn a_profile_turns_on_its_mods_and_no_others() {
        let mut mods = Mods::new();
        mods.mine = Some(vec![
            one("Axe", "Zed", &[]),
            Mine { on: false, ..one("Bow", "amy", &[]) },
            one("Cap", "Bob", &[]),
        ]);
        let profile = |name: &str, mods: &[&str]| Profile {
            name: name.into(),
            mods: mods.iter().map(|&one| one.to_owned()).collect(),
        };
        let raid = profile("Raid", &["bow", "cap", "gone"]);
        mods.profiles = vec![raid.clone(), profile("Now", &["axe", "cap", "gone"])];
        assert_eq!(mods.to_switch(&raid), (vec!["Bow.tmod".into()], vec!["Axe.tmod".into()]));
        assert_eq!(mods.profile().map(|one| one.name.as_str()), Some("Now"));
        mods.profiles.pop();
        assert_eq!(mods.profile(), None);
    }

    #[test]
    fn an_answer_about_another_folder_is_dropped() {
        let mut mods = Mods::new();
        mods.folder = "new".into();
        let read = || Message::Mine(Ok(vec![one("Axe", "Zed", &[])]));
        let _ = mods.update(Message::Of("old".into(), Box::new(read())));
        assert!(mods.mine.is_none());
        let failed = Message::Changed("x".into(), Err("It is in use.".into()));
        let _ = mods.update(Message::Of("old".into(), Box::new(failed)));
        assert_eq!(mods.trouble.as_deref(), Some("It is in use."), "what failed is still told");
        let _ = mods.update(Message::Of("new".into(), Box::new(read())));
        assert_eq!(mods.shown().len(), 1);

        mods.doing.insert("x".into());
        assert!(mods.busy());
        let done = Message::Changed("x".into(), Ok(None));
        let _ = mods.update(Message::Of("new".into(), Box::new(done)));
        assert!(!mods.busy());
    }

    #[test]
    fn a_mod_names_its_categories() {
        use btt_core::modfile::format::write_container;
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("Hat.tmod.disabled");
        let bytes = write_container(1, &[("title", "Hat"), ("tags", "Costumes, GUI,")], &[]);
        fs::write(&file, bytes.unwrap()).unwrap();
        assert_eq!(categories(&file), ["Costumes", "GUI"]);
        fs::write(&file, u64::MAX.to_le_bytes()).unwrap();
        assert!(categories(&file).is_empty());
        let list = json!([{ "type": "Mount" }, { "type": "" }, { "type": "mount" }]);
        assert_eq!(kinds(&list), ["Mount"]);
        assert_eq!(kinds(&json!({ "7": { "type": "Class" } })), ["Class"]);
    }

    #[test]
    fn a_locked_mod_stays_as_it_is() {
        let dir = tempfile::tempdir().unwrap();
        let (locked, gone) = (dir.path().join("Hat.tmod"), dir.path().join("Cap.tmod.disabled"));
        fs::write(&locked, "old").unwrap();
        fs::write(&gone, "cap").unwrap();
        let files = [locked.clone(), gone.clone()];
        let done = keeping(dir.path(), &files, || {
            fs::write(&locked, "new").unwrap();
            fs::remove_file(&gone).unwrap();
            Ok(Some("Done.".into()))
        });
        let said = "Done. Locked, so not changed: Hat.tmod, Cap.tmod.";
        assert_eq!(done, Ok(Some(said.to_owned())));
        assert_eq!(fs::read(&locked).unwrap(), b"old");
        assert_eq!(fs::read(&gone).unwrap(), b"cap");
        assert_eq!(keeping(dir.path(), &files, || Ok(None)), Ok(None));
        assert!(fs::read_dir(dir.path().join(files::OWN)).unwrap().next().is_none());
    }

    #[test]
    fn locks_move_along_with_the_game() {
        let locks =
            json!({ "d:\\game": ["a"], "d:\\game\\accounts\\x game": ["b"], "d:\\games": ["c"] });
        let moved = moved_locks(locks, Path::new("D:\\Game"), Path::new("E:\\New"));
        let wanted =
            json!({ "e:\\new": ["a"], "e:\\new\\accounts\\x game": ["b"], "d:\\games": ["c"] });
        assert_eq!(moved, wanted);
    }

    #[test]
    fn what_could_not_be_turned_is_named() {
        let answer =
            json!({ "failed": [{ "path": "C:/mods/Hat.tmod.disabled", "error": "Why." }] });
        assert_eq!(turned(&answer, true), Err("Hat.tmod could not be turned on: Why.".into()));
        assert_eq!(turned(&json!({ "failed": [] }), false), Ok(()));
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
            let want = |words: &str| Asked {
                page: 1,
                words: words.into(),
                sort: site.sorts()[0].1,
                category: String::new(),
            };
            let mut found = find(site, &want(words), &folder).unwrap();
            println!("{picture}: {:?}", found.categories);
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
        println!("newer: {}", newer(&folder, &[]).len());
        launcher.mods.page = Page::Mine;
        launcher.mods.mine = Some(after.clone());
        press(&mut launcher, "", "mine");
        let answer = call("delete_mod", vec![json!(folder), json!(after[0].path)]);
        told(&answer).unwrap();
        assert_eq!(mine(&folder).unwrap().len(), before.len() - 1);
        told(&call("undo_delete_mod", vec![answer["undo_token"].clone()])).unwrap();
        assert_eq!(mine(&folder).unwrap().len(), before.len());
        let (words, category) = ("radar".to_owned(), "Radar".to_owned());
        let want = Asked { page: 1, words, sort: "title", category };
        assert!(find(Page::Hub, &want, &folder).unwrap().mods.len() > 1);
    }
}
