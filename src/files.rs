//! The game files: which ones a folder lacks, and fetching them. A file reaches its place only
//! once its SHA-256 is right.

use std::collections::{BTreeMap, HashMap};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::time::{Duration, Instant, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use ureq::Agent;

use crate::{look, server};

const LIST_MAX: u64 = 16 * 1024 * 1024;
const WORKERS: usize = 8;
const TRIES: u32 = 5;

/// The launcher's own folder inside the game folder.
const OWN: &str = ".libretrv";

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
}

/// What the work has done so far, for the window.
#[derive(Default)]
pub struct Progress {
    pub done: AtomicU64,
    pub total: AtomicU64,
    pub stop: AtomicBool,
    /// The file begun last.
    pub file: Mutex<String>,
}

impl Progress {
    fn stopped(&self) -> bool {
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
    let list: FileList =
        serde_json::from_slice(&bytes).map_err(|_| "The file list cannot be read.".to_owned())?;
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
        return Err("The file list is for another version of the game.".into());
    }
    match list.files.iter().find(|file| !hash(&file.sha256) || !inside(&file.path)) {
        Some(file) => Err(format!("The file list names a file that is not allowed: {}", file.path)),
        None => Ok(list),
    }
}

/// Whether `path` names a file below the game folder on Windows, outside the launcher's own.
fn inside(path: &str) -> bool {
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
    remember(folder, &lock(&now));
    let mut lacking = std::mem::take(&mut *lock(&lacking));
    lacking.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(lacking)
}

/// Refuses to fetch `files` into `folder` when its disk has no room for them.
pub fn fits(folder: &Path, files: &[&FileEntry]) -> Result<(), String> {
    let parts = fs::read_dir(folder.join(OWN).join("parts")).into_iter().flatten().flatten();
    let there: u64 = parts.filter_map(|part| Some(part.metadata().ok()?.len())).sum();
    let need = files.iter().map(|file| file.size).sum::<u64>().saturating_sub(there);
    let whole = std::path::absolute(folder).unwrap_or_else(|_| folder.to_owned());
    let Ok(disks) = sysinfo::Disks::new_with_refreshed_list() else {
        return Ok(());
    };
    let disk = disks
        .iter()
        .filter(|disk| whole.starts_with(disk.mount_point()))
        .max_by_key(|disk| disk.mount_point().as_os_str().len());
    match disk.map(sysinfo::Disk::available_space) {
        Some(free) if free < need => Err(format!(
            "The game needs {} more, and the disk has {} free. Make room, or choose another folder in Settings.",
            look::size(need),
            look::size(free)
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
    let total = groups.iter().map(|group| group[0].size).sum();
    progress.total.store(total, Ordering::Relaxed);
    let parts = folder.join(OWN).join("parts");
    fs::create_dir_all(&parts).map_err(|error| cannot_write(&parts, &error))?;
    let memory = Mutex::new(remembered(folder));
    let result = each(&groups, |group| {
        let part = parts.join(&group[0].sha256);
        lock(&progress.file).clone_from(&group[0].path);
        download(agent, base, group[0], &part, progress)?;
        for (place, file) in group.iter().enumerate() {
            let to = folder.join(&file.path);
            put(&part, &to, place + 1 == group.len()).map_err(|error| cannot_write(&to, &error))?;
            if let Some(found) = seen(&to, &file.sha256) {
                lock(&memory).insert(file.path.clone(), found);
            }
        }
        Ok(())
    });
    remember(folder, &lock(&memory));
    if result.is_ok() {
        let _ = fs::remove_dir_all(&parts);
    }
    result
}

/// Runs `work` on each of `items`, [`WORKERS`] at a time, until one fails.
fn each<'a, T: Sync>(
    items: &'a [T],
    work: impl Fn(&'a T) -> Result<(), String> + Sync,
) -> Result<(), String> {
    let next = AtomicUsize::new(0);
    let failed = Mutex::new(None);
    std::thread::scope(|scope| {
        for _ in 0..WORKERS {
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

fn download(
    agent: &Agent,
    base: &str,
    file: &FileEntry,
    part: &Path,
    progress: &Progress,
) -> Result<(), String> {
    let mut tried = 0;
    loop {
        let mut counted = 0;
        let miss = match attempt(agent, base, file, part, progress, &mut counted) {
            Ok(()) => return Ok(()),
            Err(miss) if progress.stopped() => return Err(miss.why),
            Err(miss) => miss,
        };
        progress.done.fetch_sub(counted, Ordering::Relaxed);
        tried += 1;
        if tried == TRIES || miss.again == Again::Never {
            return Err(format!("{} could not be downloaded. {}", file.path, miss.why));
        }
        if miss.again == Again::Later {
            let until = Instant::now() + Duration::from_secs(1 << (tried - 1));
            while Instant::now() < until {
                if progress.stopped() {
                    return Err(STOPPED.to_owned());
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

/// One try at `file`, going on from what `part` holds. `counted` is what it added to the progress.
fn attempt(
    agent: &Agent,
    base: &str,
    file: &FileEntry,
    part: &Path,
    progress: &Progress,
    counted: &mut u64,
) -> Result<(), Miss> {
    let writes = |error: io::Error| Miss::new(Again::Now, cannot_write(part, &error));
    let mut hasher = Sha256::new();
    let mut have = 0;
    if let Ok(mut kept) = File::open(part) {
        have = feed(&mut kept, &mut hasher).map_err(writes)?;
        if have > file.size {
            (have, hasher) = (0, Sha256::new());
        }
    }
    let mut count = |bytes: u64| {
        *counted += bytes;
        progress.done.fetch_add(bytes, Ordering::Relaxed);
    };
    if have < file.size || file.size == 0 {
        let hash = &file.sha256;
        let mut asked = agent.get(format!("{base}/objects/{}/{hash}", &hash[..2]));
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
                return Err(Miss::new(again, format!("The server answered with error {status}.")));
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
        let mut from = answer.into_body().into_reader().take(file.size - have + 1);
        let mut chunk = vec![0; 64 * 1024];
        loop {
            if progress.stopped() {
                return Err(Miss::new(Again::Never, STOPPED));
            }
            let read = from.read(&mut chunk).map_err(|error| {
                Miss::new(Again::Later, format!("The download broke off: {error}."))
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
    if have < file.size {
        return Err(Miss::new(Again::Later, "The download broke off."));
    }
    if have != file.size || hex(&hasher.finalize()) != file.sha256 {
        let _ = fs::remove_file(part);
        return Err(Miss::new(Again::Now, "What arrived is not the right file."));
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

fn cannot_write(path: &Path, error: &io::Error) -> String {
    match error.kind() {
        io::ErrorKind::StorageFull => "The disk is full.".into(),
        io::ErrorKind::PermissionDenied => {
            format!("{} cannot be written. Close the game and try again.", path.display())
        }
        _ => format!("{} cannot be written: {error}.", path.display()),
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

fn hex(bytes: &[u8]) -> String {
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
mod tests {
    use std::io::{BufRead, BufReader};
    use std::net::TcpListener;
    use std::sync::Arc;

    use super::*;

    fn entry(path: &str, body: &[u8]) -> FileEntry {
        let sha256 = hex(&Sha256::digest(body));
        FileEntry { path: path.into(), size: body.len() as u64, sha256, changes: false }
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
