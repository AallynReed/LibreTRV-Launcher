//! The game files: which ones a folder lacks, and fetching them. A file reaches its place only
//! once its SHA-256 is right.

use std::collections::{BTreeMap, HashMap};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::time::{Duration, Instant, UNIX_EPOCH};

use flate2::read::GzDecoder;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use ureq::Agent;

use crate::{look, server};

const LIST_MAX: u64 = 16 * 1024 * 1024;
const WORKERS: usize = 8;
const TRIES: u32 = 5;

/// The launcher's own folder inside the game folder.
pub const OWN: &str = ".libretrv";

/// The files of a build, `builds/<build>.json`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileList {
    pub build: String,
    pub files: Vec<FileEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileEntry {
    pub path: String,
    pub size: u64,
    pub sha256: String,
    /// The game changes this file itself: it is fetched when missing and then left alone.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub changes: bool,
    /// The bytes of its compressed copy, which stands beside it with [`PACKED`] in its name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub packed: Option<u64>,
}

pub const PACKED: &str = "packed";

impl FileEntry {
    /// The bytes of the compressed copy, when there is one worth fetching.
    fn copy(&self) -> Option<u64> {
        self.packed.filter(|packed| (1..self.size).contains(packed))
    }

    /// The bytes that fetching it takes.
    pub fn cost(&self) -> u64 {
        self.copy().unwrap_or(self.size)
    }
}

/// What the work has done so far, for the window.
#[derive(Default)]
pub struct Progress {
    pub done: AtomicU64,
    pub total: AtomicU64,
    pub stop: AtomicBool,
    /// The file begun last.
    pub file: Mutex<String>,
    /// Why a file was fetched whole though it has a compressed copy, as of the first such file.
    pub whole: Mutex<Option<String>>,
}

impl Progress {
    pub fn stopped(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }
}

/// A file as it was when its hash was last right, so that it is not hashed again at each start.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Seen {
    size: u64,
    modified: u128,
    sha256: String,
}

type Memory = BTreeMap<String, Seen>;

pub const STOPPED: &str = "Stopped.";

/// The list of `build` from the server.
pub fn list(agent: &Agent, base: &str, build: &str) -> Result<FileList, String> {
    let bytes = server::get(agent, &format!("{base}/builds/{build}.json"), LIST_MAX)?;
    let list: FileList = serde_json::from_slice(&bytes)
        .map_err(|_| t!("files.the_file_list_cannot_be_read").to_owned())?;
    checked(list, build)
}

/// The newest launcher that a server hands out.
pub struct Newest {
    pub version: String,
    pub file: FileEntry,
    /// The signature of the two (`crate::update`), as hex.
    pub signature: String,
}

/// The newest launcher that the server hands out, none when it has no list of one.
pub fn launcher(agent: &Agent, base: &str) -> Option<Newest> {
    #[derive(Deserialize)]
    struct Signed {
        #[serde(flatten)]
        list: FileList,
        #[serde(default)]
        signature: String,
    }
    let bytes = server::get(agent, &format!("{base}/builds/launcher.json"), LIST_MAX).ok()?;
    let Signed { list, signature } = serde_json::from_slice(&bytes).ok()?;
    let version = list.build.clone();
    let file = checked(list, &version).ok()?.files.pop()?;
    Some(Newest { version, file, signature })
}

fn list_file(folder: &Path) -> PathBuf {
    folder.join(OWN).join("list.json")
}

/// Keeps `list` for a start without the host of the files.
pub fn keep_list(folder: &Path, list: &FileList) {
    if let Ok(text) = serde_json::to_vec(list) {
        let _ = fs::write(list_file(folder), text);
    }
}

/// The list of `build` that was kept last.
pub fn kept_list(folder: &Path, build: &str) -> Option<FileList> {
    let list = serde_json::from_slice(&fs::read(list_file(folder)).ok()?).ok()?;
    checked(list, build).ok()
}

/// The files that the launcher put in the game folder, by path, with their SHA-256. One that the
/// game changes itself is not among them.
type Fetched = BTreeMap<String, String>;

fn fetched_file(folder: &Path) -> PathBuf {
    folder.join(OWN).join("fetched.json")
}

/// The files of the build that `folder` was checked against last.
pub fn last_list(folder: &Path) -> Vec<FileEntry> {
    let list = fs::read(list_file(folder)).ok();
    let list = list.and_then(|text| serde_json::from_slice::<FileList>(&text).ok());
    list.map(|list| list.files).unwrap_or_default()
}

/// What the launcher fetched into `folder`. An older launcher wrote only its list and what it
/// checked against it; those files are then the ones.
pub fn fetched(folder: &Path) -> Fetched {
    if let Ok(text) = fs::read(fetched_file(folder)) {
        return serde_json::from_slice(&text).unwrap_or_default();
    }
    let checked = remembered(folder);
    let ours = last_list(folder)
        .into_iter()
        .filter(|file| !file.changes && checked.contains_key(&file.path));
    ours.map(|file| (file.path, file.sha256)).collect()
}

fn write_fetched(folder: &Path, files: &Fetched) -> io::Result<()> {
    let new = fetched_file(folder).with_extension("new");
    fs::write(&new, serde_json::to_vec(files)?)?;
    fs::rename(new, fetched_file(folder))
}

/// Removes the files of `folder` that the launcher fetched for an earlier build and that `list` no
/// longer has. One that is not as it was fetched stays. Returns how many went.
pub fn tidy(list: &FileList, folder: &Path) -> usize {
    if is_foreign(folder) {
        return 0;
    }
    let now: std::collections::HashSet<String> =
        list.files.iter().map(|file| file.path.to_lowercase()).collect();
    let mut kept = Fetched::new();
    let mut gone = 0;
    for (path, sha256) in fetched(folder) {
        if now.contains(&path.to_lowercase()) {
            kept.insert(path, sha256);
        } else if remove_fetched(folder, &path, &sha256).unwrap_or_else(|_| {
            kept.insert(path, sha256);
            false
        }) {
            gone += 1;
        }
    }
    let _ = write_fetched(folder, &kept);
    gone
}

/// Removes the file at `path` when it is still the one fetched, and the folders that it leaves
/// empty. False when it stays; an error when it is worth another try.
pub fn remove_fetched(folder: &Path, path: &str, sha256: &str) -> io::Result<bool> {
    let first = path.split('/').next().unwrap_or_default();
    let players = ["mods", "accounts", "trove.cfg"].contains(&first.to_lowercase().as_str());
    let at = folder.join(path);
    if players || !inside(path) || !at.is_file() || hash_of(&at)? != sha256 {
        return Ok(false);
    }
    fs::remove_file(&at)?;
    let above = Path::new(path).ancestors().skip(1).filter(|part| !part.as_os_str().is_empty());
    for part in above {
        if fs::remove_dir(folder.join(part)).is_err() {
            break;
        }
    }
    Ok(true)
}

/// How a game folder came to be: the launcher made it, or only filled an empty one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Made {
    Folder,
    Inside,
}

const MADE: &str = "made";

/// Whether everything in `folder` came there with the launcher's game; none when it held something
/// else before, or when that is not known.
pub fn made(folder: &Path) -> Option<Made> {
    match fs::read_to_string(folder.join(OWN).join(MADE)).ok()?.as_str() {
        "folder" => Some(Made::Folder),
        "inside" => Some(Made::Inside),
        _ => None,
    }
}

pub fn write_made(folder: &Path, made: Made) -> io::Result<()> {
    fs::create_dir_all(folder.join(OWN))?;
    let word = if made == Made::Folder { "folder" } else { "inside" };
    fs::write(folder.join(OWN).join(MADE), word)
}

/// Writes down that the launcher made `folder`, for one that an older launcher made.
pub fn adopt(folder: &Path) {
    if made(folder).is_none() && folder.join(OWN).exists() && !is_foreign(folder) {
        let _ = write_made(folder, Made::Folder);
    }
}

/// How a game put in `folder` now would be [`made`].
pub fn would_be_made(folder: &Path) -> Option<Made> {
    match fs::read_dir(folder).map(|mut inside| inside.next().is_none()) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Some(Made::Folder),
        Ok(true) => Some(Made::Inside),
        _ => None,
    }
}

/// In the launcher's own folder when the game around it was there first.
const FOREIGN: &str = "found";

/// Whether `folder` has a game that the launcher did not put there.
pub fn is_foreign(folder: &Path) -> bool {
    let own = folder.join(OWN);
    let game = folder.join(crate::play::EXE).is_file();
    own.join(FOREIGN).exists() || (game && !own.exists())
}

/// Fetches `file` to `to`.
pub fn one(agent: &Agent, base: &str, file: &FileEntry, to: &Path) -> Result<(), String> {
    download(agent, base, file, to, &Progress::default())
}

fn checked(list: FileList, build: &str) -> Result<FileList, String> {
    let hash = |text: &str| {
        text.len() == 64 && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
    };
    if list.build != build {
        return Err(t!("files.the_file_list_is_for_another").into());
    }
    match list.files.iter().find(|file| !hash(&file.sha256) || !inside(&file.path)) {
        Some(file) => Err(t!("files.the_file_list_names_a_file", path = file.path)),
        None => Ok(list),
    }
}

/// Whether `path` names a file below the game folder on Windows, outside the launcher's own.
pub fn inside(path: &str) -> bool {
    const DEVICES: [&str; 6] = ["con", "prn", "aux", "nul", "com", "lpt"];
    let part = |part: &str| {
        let stem = part.split('.').next().unwrap_or_default().to_ascii_lowercase();
        let name = stem.trim_end_matches(|c: char| c.is_ascii_digit());
        let device = DEVICES.contains(&name) && stem.len() <= 4;
        !part.is_empty()
            && !part.ends_with(['.', ' '])
            && !device
            && !part.contains(|c: char| c.is_control() || r#"\:*?"<>|"#.contains(c))
    };
    let first = path.split('/').next().unwrap_or_default();
    path.len() < 220 && path.split('/').all(part) && !first.eq_ignore_ascii_case(OWN)
}

/// The files of `list` that `folder` lacks or has wrong. `every` hashes each one again.
pub fn missing<'a>(
    list: &'a FileList,
    folder: &Path,
    every: bool,
    progress: &Progress,
) -> Result<Vec<&'a FileEntry>, String> {
    if is_foreign(folder) {
        let own = folder.join(OWN);
        let marked = fs::create_dir_all(&own).and_then(|()| fs::write(own.join(FOREIGN), ""));
        marked.map_err(|error| cannot_write(&own, &error))?;
    }
    let making = would_be_made(folder);
    let _ = fs::remove_file(folder.join(OWN).join("moving"));
    let before = if every { Memory::new() } else { remembered(folder) };
    let now = Mutex::new(Memory::new());
    let lacking = Mutex::new(Vec::new());
    progress.done.store(0, Ordering::Relaxed);
    let total = list.files.iter().map(|file| file.size).sum();
    progress.total.store(total, Ordering::Relaxed);
    each(&list.files, |file| {
        if progress.stopped() {
            return Err(STOPPED.to_owned());
        }
        let at = folder.join(&file.path);
        let found = seen(&at, &file.sha256);
        let right = match &found {
            None => false,
            Some(_) if file.changes => true,
            Some(found) if found.size != file.size => false,
            Some(found) if before.get(&file.path) == Some(found) => true,
            Some(_) => hash_of(&at).is_ok_and(|hash| hash == file.sha256),
        };
        match found {
            Some(found) if right => {
                lock(&now).insert(file.path.clone(), found);
            }
            _ => lock(&lacking).push(file),
        }
        progress.done.fetch_add(file.size, Ordering::Relaxed);
        Ok(())
    })?;
    // Written before the list of an earlier build is forgotten.
    let fetched = fetched(folder);
    remember(folder, &lock(&now));
    let _ = write_fetched(folder, &fetched);
    if let Some(made) = making {
        let _ = write_made(folder, made);
    }
    let mut lacking = std::mem::take(&mut *lock(&lacking));
    lacking.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(lacking)
}

/// Refuses to fetch `files` into `folder` when its disk has no room for them.
pub fn fits(folder: &Path, files: &[&FileEntry]) -> Result<(), String> {
    let parts = folder.join(OWN).join("parts");
    let there = |file: &FileEntry| parts.join(&file.sha256).metadata().map_or(0, |at| at.len());
    let need = files.iter().map(|file| file.size.saturating_sub(there(file))).sum::<u64>();
    // The copies that are unpacked at one time.
    let mut copies: Vec<u64> = files.iter().filter_map(|file| file.copy()).collect();
    copies.sort_unstable_by(|a, b| b.cmp(a));
    room(folder, need + copies.iter().take(WORKERS).sum::<u64>())
}

/// Refuses when the disk of `folder` has no room for `need` bytes.
pub fn room(folder: &Path, need: u64) -> Result<(), String> {
    let whole = std::path::absolute(folder).unwrap_or_else(|_| folder.to_owned());
    let Ok(disks) = sysinfo::Disks::new_with_refreshed_list() else {
        return Ok(());
    };
    let disk = disks
        .iter()
        .filter(|disk| whole.starts_with(disk.mount_point()))
        .max_by_key(|disk| disk.mount_point().as_os_str().len());
    match disk.map(sysinfo::Disk::available_space) {
        Some(free) if free < need => Err(t!(
            "files.the_game_needs_more_and_the",
            need = look::size(need),
            free = look::size(free)
        )),
        _ => Ok(()),
    }
}

/// Fetches `files` from `base` into `folder`. What is fetched stays when it stops halfway.
pub fn fetch(
    agent: &Agent,
    base: &str,
    folder: &Path,
    files: &[&FileEntry],
    progress: &Progress,
) -> Result<(), String> {
    let mut by_hash: HashMap<&str, Vec<&FileEntry>> = HashMap::new();
    for &file in files {
        by_hash.entry(&file.sha256).or_default().push(file);
    }
    let groups: Vec<Vec<&FileEntry>> = by_hash.into_values().collect();
    progress.done.store(0, Ordering::Relaxed);
    let parts = folder.join(OWN).join("parts");
    fs::create_dir_all(&parts).map_err(|error| cannot_write(&parts, &error))?;
    let total = groups.iter().map(|group| left(group[0], &parts.join(&group[0].sha256))).sum();
    progress.total.store(total, Ordering::Relaxed);
    let memory = Mutex::new(remembered(folder));
    let ours = Mutex::new(fetched(folder));
    let result = each(&groups, |group| {
        let part = parts.join(&group[0].sha256);
        lock(&progress.file).clone_from(&group[0].path);
        download(agent, base, group[0], &part, progress)?;
        for (place, file) in group.iter().enumerate() {
            let to = folder.join(&file.path);
            put(&part, &to, place + 1 == group.len()).map_err(|error| cannot_write(&to, &error))?;
            if !file.changes {
                lock(&ours).insert(file.path.clone(), file.sha256.clone());
            }
            if let Some(found) = seen(&to, &file.sha256) {
                lock(&memory).insert(file.path.clone(), found);
            }
        }
        Ok(())
    });
    remember(folder, &lock(&memory));
    let written = write_fetched(folder, &lock(&ours));
    let result =
        result.and_then(|()| written.map_err(|error| cannot_write(&fetched_file(folder), &error)));
    if result.is_ok() {
        let _ = fs::remove_dir_all(&parts);
    }
    result
}

/// Runs `work` on each of `items`, [`WORKERS`] at a time, until one fails.
pub fn each<'a, T: Sync>(
    items: &'a [T],
    work: impl Fn(&'a T) -> Result<(), String> + Sync,
) -> Result<(), String> {
    each_of(items, WORKERS, work)
}

/// [`each`], `workers` at a time.
pub fn each_of<'a, T: Sync>(
    items: &'a [T],
    workers: usize,
    work: impl Fn(&'a T) -> Result<(), String> + Sync,
) -> Result<(), String> {
    let next = AtomicUsize::new(0);
    let failed = Mutex::new(None);
    std::thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(|| {
                while lock(&failed).is_none()
                    && let Some(item) = items.get(next.fetch_add(1, Ordering::Relaxed))
                {
                    if let Err(error) = work(item) {
                        lock(&failed).get_or_insert(error);
                    }
                }
            });
        }
    });
    match lock(&failed).take() {
        Some(error) => Err(error),
        None => Ok(()),
    }
}

/// The bytes that [`download`] counts for `file`: one that was begun whole goes on so.
pub fn left(file: &FileEntry, part: &Path) -> u64 {
    if part.exists() { file.size } else { file.cost() }
}

/// Fetches `file` to `part`: its compressed copy when it has one, and else, or when that copy is
/// missing or not right, the file itself.
pub fn download(
    agent: &Agent,
    base: &str,
    file: &FileEntry,
    part: &Path,
    progress: &Progress,
) -> Result<(), String> {
    let failed = |miss: Miss| t!("files.could_not_be_downloaded", path = file.path, why = miss.why);
    let hash = &file.sha256;
    let object = format!("{base}/objects/{}/{hash}", &hash[..2]);
    if let Some(size) = file.copy().filter(|_| !part.exists()) {
        let copy = part.with_extension(PACKED);
        let wanted = Wanted { url: format!("{object}.{PACKED}"), size, sha256: None };
        let mut counted = 0;
        let fetched = persist(agent, &wanted, &copy, progress, &mut counted);
        let miss = match fetched.and_then(|()| unpack(&copy, part, file)) {
            Ok(()) => return Ok(()),
            Err(miss) if progress.stopped() => return Err(miss.why),
            Err(miss) if miss.again == Again::Later => return Err(failed(miss)),
            Err(miss) => miss,
        };
        let _ = fs::remove_file(&copy);
        lock(&progress.whole).get_or_insert(failed(miss));
        progress.done.fetch_sub(counted, Ordering::Relaxed);
        progress.total.fetch_add(file.size - size, Ordering::Relaxed);
    }
    let wanted = Wanted { url: object, size: file.size, sha256: Some(hash) };
    match persist(agent, &wanted, part, progress, &mut 0) {
        Err(miss) if progress.stopped() => Err(miss.why),
        done => done.map_err(failed),
    }
}

/// Unpacks `copy` to `part`, no further than the size of `file`.
fn unpack(copy: &Path, part: &Path, file: &FileEntry) -> Result<(), Miss> {
    let writes = |error: io::Error| Miss::new(Again::Never, cannot_write(part, &error));
    let mut from = GzDecoder::new(File::open(copy).map_err(writes)?).take(file.size + 1);
    let mut to = File::create(part).map_err(writes)?;
    let (mut hasher, mut size, mut chunk) = (Sha256::new(), 0, vec![0; 64 * 1024]);
    let right = loop {
        match from.read(&mut chunk) {
            Ok(0) => break size == file.size && hex(&hasher.finalize()) == file.sha256,
            Ok(read) => {
                if let Err(error) = to.write_all(&chunk[..read]) {
                    let _ = fs::remove_file(part);
                    return Err(writes(error));
                }
                hasher.update(&chunk[..read]);
                size += read as u64;
            }
            Err(_) => break false,
        }
    };
    drop(to);
    if !right {
        let _ = fs::remove_file(part);
        return Err(Miss::new(Again::Never, t!("files.what_arrived_is_not_the_right")));
    }
    let _ = fs::remove_file(copy);
    Ok(())
}

/// What to fetch, and what it has to be.
struct Wanted<'a> {
    url: String,
    size: u64,
    /// None for a compressed copy, which is checked once it is unpacked.
    sha256: Option<&'a str>,
}

/// Tries until it has `wanted`. `counted` is what that added to the progress.
fn persist(
    agent: &Agent,
    wanted: &Wanted<'_>,
    part: &Path,
    progress: &Progress,
    counted: &mut u64,
) -> Result<(), Miss> {
    let mut tried = 0;
    loop {
        *counted = 0;
        let miss = match attempt(agent, wanted, part, progress, counted) {
            Ok(()) => return Ok(()),
            Err(miss) if progress.stopped() => return Err(miss),
            Err(miss) => miss,
        };
        progress.done.fetch_sub(*counted, Ordering::Relaxed);
        *counted = 0;
        tried += 1;
        if tried == TRIES || miss.again == Again::Never {
            return Err(miss);
        }
        if miss.again == Again::Later {
            let until = Instant::now() + Duration::from_secs(1 << (tried - 1));
            while Instant::now() < until {
                if progress.stopped() {
                    return Err(Miss::new(Again::Never, STOPPED));
                }
                std::thread::sleep(Duration::from_millis(100));
            }
        }
    }
}

/// Whether another try may help.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Again {
    Now,
    /// After a pause, twice as long each time.
    Later,
    Never,
}

/// Why a try failed.
struct Miss {
    why: String,
    again: Again,
}

impl Miss {
    fn new(again: Again, why: impl Into<String>) -> Self {
        Self { why: why.into(), again }
    }
}

/// One try at `wanted`, going on from what `part` holds. `counted` is what it added to the progress.
fn attempt(
    agent: &Agent,
    wanted: &Wanted<'_>,
    part: &Path,
    progress: &Progress,
    counted: &mut u64,
) -> Result<(), Miss> {
    let writes = |error: io::Error| Miss::new(Again::Now, cannot_write(part, &error));
    let mut hasher = Sha256::new();
    let mut have = 0;
    if let Ok(mut kept) = File::open(part) {
        have = feed(&mut kept, &mut hasher).map_err(writes)?;
        if have > wanted.size {
            (have, hasher) = (0, Sha256::new());
        }
    }
    let mut count = |bytes: u64| {
        *counted += bytes;
        progress.done.fetch_add(bytes, Ordering::Relaxed);
    };
    if have < wanted.size || wanted.size == 0 {
        // Encoded on the way, a part would not go on where it broke off.
        let mut asked = agent.get(&wanted.url).header("Accept-Encoding", "identity");
        if have > 0 {
            asked = asked.header("Range", format!("bytes={have}-"));
        }
        let answer =
            asked.call().map_err(|error| Miss::new(Again::Later, server::unreachable(&error)))?;
        match answer.status().as_u16() {
            206 if have > 0 => {}
            200 => (have, hasher) = (0, Sha256::new()),
            status => {
                let again = match status {
                    416 => {
                        let _ = fs::remove_file(part);
                        Again::Now
                    }
                    408 | 429 | 500.. => Again::Later,
                    _ => Again::Never,
                };
                return Err(Miss::new(again, t!("files.the_server_answered_with_error", status)));
            }
        }
        let mut to = OpenOptions::new()
            .create(true)
            .write(true)
            .append(have > 0)
            .truncate(have == 0)
            .open(part)
            .map_err(writes)?;
        count(have);
        let mut from = answer.into_body().into_reader().take(wanted.size - have + 1);
        let mut chunk = vec![0; 64 * 1024];
        loop {
            if progress.stopped() {
                return Err(Miss::new(Again::Never, STOPPED));
            }
            let read = from.read(&mut chunk).map_err(|error| {
                Miss::new(Again::Later, t!("files.the_download_broke_off_with", error))
            })?;
            if read == 0 {
                break;
            }
            to.write_all(&chunk[..read]).map_err(writes)?;
            hasher.update(&chunk[..read]);
            have += read as u64;
            count(read as u64);
        }
        to.sync_data().map_err(writes)?;
    } else {
        count(have);
    }
    if have < wanted.size {
        return Err(Miss::new(Again::Later, t!("files.the_download_broke_off")));
    }
    let right = wanted.sha256.is_none_or(|sha256| hex(&hasher.finalize()) == sha256);
    if have != wanted.size || !right {
        let _ = fs::remove_file(part);
        return Err(Miss::new(Again::Now, t!("files.what_arrived_is_not_the_right")));
    }
    Ok(())
}

/// Puts `part` at `to`, moved when this is its `last` place.
fn put(part: &Path, to: &Path, last: bool) -> io::Result<()> {
    if let Some(parent) = to.parent() {
        fs::create_dir_all(parent)?;
    }
    if last {
        return fs::rename(part, to);
    }
    let beside = part.with_extension("copy");
    fs::copy(part, &beside)?;
    fs::rename(&beside, to)
}

pub fn cannot_write(path: &Path, error: &io::Error) -> String {
    match error.kind() {
        io::ErrorKind::StorageFull => t!("files.the_disk_is_full").into(),
        io::ErrorKind::PermissionDenied => {
            t!("files.cannot_be_written_close_the_game", path = path.display())
        }
        _ => t!("files.cannot_be_written", path = path.display(), error),
    }
}

fn feed(from: &mut File, hasher: &mut Sha256) -> io::Result<u64> {
    let mut chunk = vec![0; 256 * 1024];
    let mut size = 0;
    loop {
        match from.read(&mut chunk)? {
            0 => return Ok(size),
            read => {
                hasher.update(&chunk[..read]);
                size += read as u64;
            }
        }
    }
}

pub fn hash_of(path: &Path) -> io::Result<String> {
    let mut hasher = Sha256::new();
    feed(&mut File::open(path)?, &mut hasher)?;
    Ok(hex(&hasher.finalize()))
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn seen(path: &Path, sha256: &str) -> Option<Seen> {
    let about = fs::metadata(path).ok().filter(fs::Metadata::is_file)?;
    let modified = about.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
    Some(Seen { size: about.len(), modified: modified.as_nanos(), sha256: sha256.to_owned() })
}

fn memory_file(folder: &Path) -> PathBuf {
    folder.join(OWN).join("files.json")
}

fn remembered(folder: &Path) -> Memory {
    let text = fs::read(memory_file(folder)).unwrap_or_default();
    serde_json::from_slice(&text).unwrap_or_default()
}

/// Losing this only costs a longer check at the next start.
fn remember(folder: &Path, memory: &Memory) {
    let _ = fs::create_dir_all(folder.join(OWN));
    if let Ok(text) = serde_json::to_vec(memory) {
        let _ = fs::write(memory_file(folder), text);
    }
}

pub fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

#[cfg(test)]
pub mod tests {
    use std::io::{BufRead, BufReader};
    use std::net::TcpListener;
    use std::sync::Arc;

    use super::*;

    pub fn entry(path: &str, body: &[u8]) -> FileEntry {
        let sha256 = hex(&Sha256::digest(body));
        let size = body.len() as u64;
        FileEntry { path: path.into(), size, sha256, changes: false, packed: None }
    }

    pub fn gzip(body: &[u8]) -> Vec<u8> {
        let mut packer = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::best());
        packer.write_all(body).unwrap();
        packer.finish().unwrap()
    }

    /// Serves `pages` by the end of their path; the paths asked for.
    pub fn pages(pages: Vec<(String, Vec<u8>)>) -> (String, Arc<Mutex<Vec<String>>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let asked = Arc::new(Mutex::new(Vec::new()));
        let log = Arc::clone(&asked);
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let mut lines = BufReader::new(stream.try_clone().unwrap()).lines();
                let Some(Ok(first)) = lines.next() else { continue };
                let rest = lines.map_while(Result::ok).take_while(|line| !line.is_empty());
                let encoded = |line: &String| line.to_lowercase().starts_with("accept-encoding");
                let encoded = rest.filter(encoded).any(|line| !line.ends_with("identity"));
                let path = first.split(' ').nth(1).unwrap().to_owned();
                assert!(!encoded || path.starts_with("/builds/"), "asked for as it is");
                let page = pages.iter().find(|(end, _)| path.ends_with(end));
                let (status, body) =
                    page.map_or(("404 Not Found", &[][..]), |(_, body)| ("200 OK", body));
                lock(&log).push(path.rsplit('/').next().unwrap().to_owned());
                let size = body.len();
                let head = format!("HTTP/1.1 {status}\r\nContent-Length: {size}\r\n");
                let _ = stream.write_all(format!("{head}Connection: close\r\n\r\n").as_bytes());
                let _ = stream.write_all(body);
            }
        });
        (base, asked)
    }

    #[test]
    fn a_compressed_copy_is_fetched_and_checked() {
        let dir = tempfile::tempdir().unwrap();
        let body = b"many words ".repeat(20_000);
        let copy = gzip(&body);
        let packed = Some(copy.len() as u64);
        let file = FileEntry { packed, ..entry("a.txt", &body) };
        let name = format!("{}.packed", file.sha256);
        let (base, asked) = pages(vec![(name.clone(), copy)]);
        let progress = Progress::default();
        fits(dir.path(), &[&file]).unwrap();
        fetch(&server::agent(), &base, dir.path(), &[&file], &progress).unwrap();
        assert_eq!(fs::read(dir.path().join("a.txt")).unwrap(), body);
        assert_eq!(*lock(&asked), [name]);
        assert_eq!(progress.total.load(Ordering::Relaxed), file.cost());
        assert_eq!(progress.done.load(Ordering::Relaxed), file.cost());
        assert!(!dir.path().join(OWN).join("parts").exists());
        assert!(lock(&progress.whole).is_none());
    }

    #[test]
    fn a_bad_copy_gives_way_to_the_file() {
        let body = b"many words ".repeat(20_000);
        let copies = [
            None,
            Some(b"no gzip at all".to_vec()),
            Some(gzip(b"something else")),
            Some(gzip(&vec![0; 50_000_000])),
            Some(gzip(&body)[..100].to_vec()),
        ];
        for copy in copies {
            let dir = tempfile::tempdir().unwrap();
            let packed = Some(copy.as_ref().map_or(99, Vec::len) as u64);
            let file = FileEntry { packed, ..entry("a.txt", &body) };
            let whole = (file.sha256.clone(), body.clone());
            let copy = copy.map(|copy| (format!("{}.packed", file.sha256), copy));
            let (base, asked) = pages(copy.into_iter().chain([whole]).collect());
            let progress = Progress::default();
            fetch(&server::agent(), &base, dir.path(), &[&file], &progress).unwrap();
            assert_eq!(fs::read(dir.path().join("a.txt")).unwrap(), body);
            assert_eq!(lock(&asked).last(), Some(&file.sha256));
            assert_eq!(progress.total.load(Ordering::Relaxed), file.size);
            assert_eq!(progress.done.load(Ordering::Relaxed), file.size);
            assert!(lock(&progress.whole).as_ref().is_some_and(|why| why.contains("a.txt")));
        }
    }

    /// Serves `bodies` by hash with ranges; each request's range is kept. `cut` ends the first
    /// answer after that many bytes.
    fn serve(bodies: Vec<Vec<u8>>, cut: Option<usize>) -> (String, Arc<Mutex<Vec<Option<usize>>>>) {
        serve_busy(bodies, cut, false)
    }

    /// As [`serve`]; `busy` answers the second request with an error 503.
    fn serve_busy(
        bodies: Vec<Vec<u8>>,
        cut: Option<usize>,
        busy: bool,
    ) -> (String, Arc<Mutex<Vec<Option<usize>>>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let asked = Arc::new(Mutex::new(Vec::new()));
        let log = Arc::clone(&asked);
        std::thread::spawn(move || {
            let mut cut = cut;
            let mut busy = busy;
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let mut lines = BufReader::new(stream.try_clone().unwrap()).lines();
                let Some(Ok(first)) = lines.next() else { continue };
                let mut from = None;
                for line in lines.map_while(Result::ok).take_while(|line| !line.is_empty()) {
                    let line = line.to_ascii_lowercase();
                    if let Some(range) = line.strip_prefix("range: bytes=") {
                        from = range.trim_end_matches('-').parse().ok();
                    }
                }
                lock(&log).push(from);
                let hash = first.split([' ', '/']).rfind(|part| part.len() == 64).unwrap();
                let body = bodies.iter().find(|body| hex(&Sha256::digest(body)) == hash);
                let head = |status, size| {
                    format!(
                        "HTTP/1.1 {status}\r\nContent-Length: {size}\r\nConnection: close\r\n\r\n"
                    )
                };
                if busy && lock(&log).len() == 2 {
                    busy = false;
                    stream.write_all(head("503 Busy", 0).as_bytes()).unwrap();
                    continue;
                }
                let Some(body) = body else {
                    stream.write_all(head("404 Not Found", 0).as_bytes()).unwrap();
                    continue;
                };
                let rest = &body[from.unwrap_or(0)..];
                let status = if from.is_some() { "206 Partial Content" } else { "200 OK" };
                stream.write_all(head(status, rest.len()).as_bytes()).unwrap();
                let sent = cut.take().unwrap_or(rest.len()).min(rest.len());
                let _ = stream.write_all(&rest[..sent]);
            }
        });
        (base, asked)
    }

    #[test]
    fn paths_stay_in_the_game_folder() {
        for good in ["Trove_x64.exe", "ui/index.tfi", "XIGNCODE/Client/1__live/x.xem", "a b/c.txt"]
        {
            assert!(inside(good), "{good}");
        }
        let bad = [
            "",
            "/x",
            "../x",
            "a/../b",
            "a//b",
            "a/",
            "C:/x",
            "a\\b",
            "x.",
            "x ",
            "nul",
            "a/CON.txt",
            "com1",
            ".libretrv/files.json",
            ".LibreTRV/x",
            "a:b",
            "a\nb",
        ];
        for bad in bad {
            assert!(!inside(bad), "{bad:?}");
        }
    }

    #[test]
    fn a_list_for_another_build_or_with_a_bad_file_is_refused() {
        let list = |path: &str| FileList { build: "B".into(), files: vec![entry(path, b"x")] };
        assert!(checked(list("x"), "B").is_ok());
        assert!(checked(list("x"), "C").is_err());
        assert!(checked(list("../x"), "B").is_err());
        let mut odd = list("x");
        odd.files[0].sha256 = "../..".into();
        assert!(checked(odd, "B").is_err());
    }

    #[test]
    fn fetches_what_is_missing_and_mends_what_changed() {
        let dir = tempfile::tempdir().unwrap();
        let bodies = [b"one".to_vec(), vec![7; 200_000], Vec::new()];
        let mut files = vec![
            entry("a.txt", &bodies[0]),
            entry("deep/er/b.bin", &bodies[1]),
            entry("deep/same.txt", &bodies[0]),
            entry("empty", &bodies[2]),
        ];
        files.push(FileEntry { changes: true, ..entry("own.cfg", &bodies[0]) });
        let list = FileList { build: "B".into(), files };
        let (base, _) = serve(bodies.to_vec(), None);
        let (agent, progress) = (server::agent(), Progress::default());
        let lacks = |every| -> Vec<String> {
            let files = missing(&list, dir.path(), every, &progress).unwrap();
            files.iter().map(|file| file.path.clone()).collect()
        };
        assert_eq!(lacks(false).len(), 5);
        let all: Vec<&FileEntry> = list.files.iter().collect();
        fetch(&agent, &base, dir.path(), &all, &progress).unwrap();
        assert_eq!(progress.done.load(Ordering::Relaxed), 200_003);
        assert_eq!(progress.total.load(Ordering::Relaxed), 200_003);
        assert_eq!(fs::read(dir.path().join("deep/same.txt")).unwrap(), b"one");
        assert!(lacks(false).is_empty() && lacks(true).is_empty());
        assert!(!dir.path().join(OWN).join("parts").exists());

        fs::write(dir.path().join("a.txt"), "two").unwrap();
        fs::write(dir.path().join("own.cfg"), "the game's own").unwrap();
        fs::remove_file(dir.path().join("empty")).unwrap();
        assert_eq!(lacks(false), ["a.txt", "empty"]);
    }

    #[test]
    fn goes_on_where_it_broke_off() {
        let dir = tempfile::tempdir().unwrap();
        let body: Vec<u8> = (0..150_000_u32).map(|n| n as u8).collect();
        let file = entry("big", &body);
        let (base, asked) = serve(vec![body.clone()], Some(100_000));
        let progress = Progress::default();
        fetch(&server::agent(), &base, dir.path(), &[&file], &progress).unwrap();
        assert_eq!(fs::read(dir.path().join("big")).unwrap(), body);
        assert_eq!(progress.done.load(Ordering::Relaxed), 150_000);
        let asked = lock(&asked).clone();
        assert_eq!(asked.len(), 2);
        assert!(asked[0].is_none() && asked[1].is_some_and(|from| from > 0));
    }

    #[test]
    fn a_busy_server_costs_nothing_that_arrived() {
        let dir = tempfile::tempdir().unwrap();
        let body: Vec<u8> = (0..150_000_u32).map(|n| n as u8).collect();
        let file = entry("big", &body);
        let (base, asked) = serve_busy(vec![body.clone()], Some(100_000), true);
        let progress = Progress::default();
        fetch(&server::agent(), &base, dir.path(), &[&file], &progress).unwrap();
        assert_eq!(fs::read(dir.path().join("big")).unwrap(), body);
        let asked = lock(&asked).clone();
        assert!(asked.len() == 3 && asked[1] == asked[2] && asked[2].is_some());
    }

    #[test]
    fn a_game_that_was_there_first_is_left_alone() {
        let dir = tempfile::tempdir().unwrap();
        let list = FileList { build: "B".into(), files: vec![entry("x", b"x")] };
        let check = |folder: &Path| missing(&list, folder, false, &Progress::default()).map(drop);
        let game = |folder: &Path| {
            fs::create_dir_all(folder).unwrap();
            fs::write(folder.join(crate::play::EXE), "game").unwrap();
        };
        let (own, other) = (dir.path().join("own"), dir.path().join("other"));
        check(&own).unwrap();
        game(&own);
        check(&own).unwrap();
        assert!(!is_foreign(&own));
        game(&other);
        assert!(is_foreign(&other));
        check(&other).unwrap();
        assert!(is_foreign(&other), "a check does not make it the launcher's");
    }

    #[test]
    fn files_that_a_newer_build_lacks_go() {
        let dir = tempfile::tempdir().unwrap();
        let game = dir.path().join("Game");
        let bodies = [b"one".to_vec(), b"two".to_vec()];
        let (base, _) = serve(bodies.to_vec(), None);
        let config = FileEntry { changes: true, ..entry("other.cfg", b"one") };
        let paths = ["a.exe", "ui/Old/a.swf", "ui/old2.swf", "changed", "mods/x.tmod", "Trove.cfg"];
        let mut files: Vec<FileEntry> = paths.iter().map(|path| entry(path, b"one")).collect();
        files.push(config);
        let old = FileList { build: "A".into(), files };
        let progress = Progress::default();
        let all = missing(&old, &game, false, &progress).unwrap();
        fetch(&server::agent(), &base, &game, &all, &progress).unwrap();
        keep_list(&game, &old);
        let put = |path: &str, text: &str| fs::write(game.join(path), text).unwrap();
        put("changed", "the player's");
        put("ui/own.txt", "the player's");
        assert_eq!(tidy(&old, &game), 0);

        let files = vec![entry("A.EXE", b"one"), entry("new", b"two")];
        let new = FileList { build: "B".into(), files };
        // An install by a launcher that did not write down what it fetched.
        fs::remove_file(fetched_file(&game)).unwrap();
        let lacking = missing(&new, &game, true, &progress).unwrap();
        assert_eq!(lacking.len(), 1);
        keep_list(&game, &new);
        assert!(game.join("ui/Old/a.swf").exists(), "a check removes nothing");
        fetch(&server::agent(), &base, &game, &lacking, &progress).unwrap();
        assert_eq!(tidy(&new, &game), 2);
        for stays in
            ["a.exe", "new", "changed", "ui/own.txt", "mods/x.tmod", "Trove.cfg", "other.cfg"]
        {
            assert!(game.join(stays).exists(), "{stays}");
        }
        assert!(!game.join("ui/Old").exists() && !game.join("ui/old2.swf").exists());
        assert_eq!(tidy(&new, &game), 0);

        let empty = FileList { build: "C".into(), files: Vec::new() };
        fs::write(game.join(OWN).join(FOREIGN), "").unwrap();
        assert_eq!(tidy(&empty, &game), 0, "another's game is left alone");
    }

    #[test]
    fn a_folder_remembers_who_made_it() {
        let dir = tempfile::tempdir().unwrap();
        let list = FileList { build: "B".into(), files: vec![entry("x", b"x")] };
        let check = |name: &str| {
            let folder = dir.path().join(name);
            missing(&list, &folder, false, &Progress::default()).unwrap();
            missing(&list, &folder, false, &Progress::default()).unwrap();
            made(&folder)
        };
        fs::create_dir(dir.path().join("empty")).unwrap();
        fs::create_dir(dir.path().join("full")).unwrap();
        fs::write(dir.path().join("full/diary.txt"), "").unwrap();
        assert_eq!(check("none"), Some(Made::Folder));
        assert_eq!(check("empty"), Some(Made::Inside));
        assert_eq!(check("full"), None);
    }

    #[test]
    fn the_list_is_kept_for_its_build() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join(OWN)).unwrap();
        let list = FileList { build: "B".into(), files: vec![entry("x", b"x")] };
        assert!(kept_list(dir.path(), "B").is_none());
        keep_list(dir.path(), &list);
        assert_eq!(kept_list(dir.path(), "B").unwrap().files, list.files);
        assert!(kept_list(dir.path(), "C").is_none());
    }

    #[test]
    fn a_wrong_file_never_reaches_its_place() {
        let dir = tempfile::tempdir().unwrap();
        let parts = dir.path().join(OWN).join("parts");
        let (base, _) = serve(vec![b"right".to_vec()], None);
        let file = entry("x", b"right");
        fs::create_dir_all(&parts).unwrap();
        fs::write(parts.join(&file.sha256), b"wrong").unwrap();
        let progress = Progress::default();
        fetch(&server::agent(), &base, dir.path(), &[&file], &progress).unwrap();
        assert_eq!(fs::read(dir.path().join("x")).unwrap(), b"right");

        let unknown = entry("y", b"not served");
        let refused = fetch(&server::agent(), &base, dir.path(), &[&unknown], &progress);
        assert!(refused.unwrap_err().contains("404"));
        assert!(!dir.path().join("y").exists());
    }
}
