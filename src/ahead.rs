//! The next build, downloaded before the server moves to it. What is new in it waits in the game's
//! `.libretrv/next` by its SHA-256; the game's own files stay as they are until the update takes it.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, TryLockError};
use std::time::{Duration, Instant};

use ureq::Agent;

use crate::files::{self, FileEntry, OWN, PACKED, Progress, STOPPED};

pub const NEXT: &str = "next";

/// Few, since the player does something else meanwhile.
const WORKERS: usize = 2;

/// How long after a failure it tries again.
const AGAIN: Duration = Duration::from_secs(10 * 60);

/// What is downloaded ahead: the build, from where and for which game folder.
#[derive(Clone, PartialEq, Eq)]
pub struct Job {
    pub base: String,
    pub folder: PathBuf,
    pub build: String,
}

#[derive(Default, PartialEq, Eq)]
pub enum State {
    #[default]
    Idle,
    Getting,
    Done,
    Failed,
}

#[derive(Default)]
pub struct Ahead {
    pub state: State,
    pub progress: Arc<Progress>,
    /// What `state` is about.
    pub job: Option<Job>,
    failed: Option<Instant>,
    /// Held by whatever works in the folder of the next build.
    pub alone: Arc<Mutex<()>>,
    /// How many downloads began.
    pub begun: Arc<AtomicU64>,
}

impl Ahead {
    /// Whether to begin `job` now; the state is then [`State::Getting`].
    pub fn begin(&mut self, job: Job) -> bool {
        let same = self.job.as_ref() == Some(&job);
        let wait = match self.state {
            State::Idle => false,
            State::Getting | State::Done => same,
            State::Failed => same && self.failed.is_some_and(|at| at.elapsed() < AGAIN),
        };
        if wait {
            return false;
        }
        self.stop();
        self.progress = Arc::default();
        self.state = State::Getting;
        self.job = Some(job);
        self.begun.fetch_add(1, Ordering::Relaxed);
        true
    }

    pub fn begun(&self) -> u64 {
        self.begun.load(Ordering::Relaxed)
    }

    /// Stops the download; what is there stays. One that is done stays so.
    pub fn stop(&mut self) {
        self.progress.stop.store(true, Ordering::Relaxed);
        if self.state != State::Done {
            self.state = State::Idle;
        }
    }

    /// Takes the end of the download `progress`; why it failed.
    pub fn ended(&mut self, progress: &Arc<Progress>, done: Result<(), String>) -> Option<String> {
        if !Arc::ptr_eq(progress, &self.progress) || self.state != State::Getting {
            return None;
        }
        match done {
            Ok(()) => self.state = State::Done,
            Err(why) => {
                (self.state, self.failed) = (State::Failed, Some(Instant::now()));
                return Some(why);
            }
        }
        None
    }

    /// Stops and forgets what was downloaded.
    pub fn reset(&mut self) {
        self.stop();
        self.state = State::Idle;
    }
}

/// The folder of the next build for one job alone; none when another does not end soon.
pub fn alone(lock: &Mutex<()>) -> Option<MutexGuard<'_, ()>> {
    let until = Instant::now() + Duration::from_secs(10);
    loop {
        match lock.try_lock() {
            Ok(held) => return Some(held),
            Err(TryLockError::Poisoned(held)) => return Some(held.into_inner()),
            Err(TryLockError::WouldBlock) if Instant::now() > until => return None,
            Err(TryLockError::WouldBlock) => std::thread::sleep(Duration::from_millis(50)),
        }
    }
}

fn next(folder: &Path) -> PathBuf {
    folder.join(OWN).join(NEXT)
}

/// Whether the whole of `file` is there, by its size; its SHA-256 is checked when it is taken.
fn is_there(next: &Path, file: &FileEntry) -> bool {
    next.join(&file.sha256).metadata().is_ok_and(|about| about.len() == file.size)
}

/// Downloads what `job`'s build has and the folder's build does not.
pub fn run(agent: &Agent, job: &Job, lock: &Mutex<()>, progress: &Progress) -> Result<(), String> {
    let Some(_held) = alone(lock) else { return Err(STOPPED.to_owned()) };
    let list = files::list(agent, &job.base, &job.build)?;
    let now = files::last_list(&job.folder);
    let now: HashSet<(String, &str)> =
        now.iter().map(|file| (file.path.to_lowercase(), file.sha256.as_str())).collect();
    let new = list.files.iter().filter(|file| {
        !file.changes && !now.contains(&(file.path.to_lowercase(), file.sha256.as_str()))
    });
    let new: HashMap<&str, &FileEntry> = new.map(|file| (file.sha256.as_str(), file)).collect();
    let next = next(&job.folder);
    fs::create_dir_all(&next).map_err(|error| files::cannot_write(&next, &error))?;
    for entry in fs::read_dir(&next).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if !new.contains_key(name.split('.').next().unwrap_or_default()) {
            let _ = fs::remove_file(entry.path());
        }
    }
    let mut lacking: Vec<&FileEntry> =
        new.into_values().filter(|file| !is_there(&next, file)).collect();
    lacking.sort_by(|a, b| a.path.cmp(&b.path));
    let total = lacking.iter().map(|file| files::left(file, &next.join(&file.sha256))).sum();
    progress.total.store(total, Ordering::Relaxed);
    files::room(&job.folder, lacking.iter().map(|file| file.size).sum())?;
    files::each_of(&lacking, WORKERS, |file| {
        if progress.stopped() {
            return Err(STOPPED.to_owned());
        }
        files::download(agent, &job.base, file, &next.join(&file.sha256), progress)
    })
}

/// The bytes that are left to download of `files`.
pub fn left(folder: &Path, files: &[&FileEntry]) -> u64 {
    let next = next(folder);
    let once: HashMap<&str, &&FileEntry> =
        files.iter().map(|file| (file.sha256.as_str(), file)).collect();
    once.into_values().filter(|file| !is_there(&next, file)).map(|file| file.cost()).sum()
}

/// Moves what is there of `files` to `parts`, where the update looks for it and checks it.
pub fn take(folder: &Path, files: &[&FileEntry]) {
    let (next, parts) = (next(folder), folder.join(OWN).join("parts"));
    if !next.is_dir() || fs::create_dir_all(&parts).is_err() {
        return;
    }
    for file in files {
        for name in [file.sha256.clone(), format!("{}.{PACKED}", file.sha256)] {
            let (from, to) = (next.join(&name), parts.join(&name));
            if from.is_file() && !to.exists() {
                let _ = fs::rename(from, to);
            }
        }
    }
}

/// Removes what was downloaded ahead for `folder`.
pub fn clear(folder: &Path) {
    let next = next(folder);
    if next.is_dir() {
        let _ = fs::remove_dir_all(next);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files::tests::{entry, gzip, pages};
    use crate::files::{FileList, fetch, keep_list, missing};
    use crate::server;

    #[test]
    fn the_next_build_waits_beside_the_game() {
        let dir = tempfile::tempdir().unwrap();
        let game = dir.path().join("Game");
        let long = b"many words ".repeat(20_000);
        let copy = gzip(&long);
        let packed = Some(copy.len() as u64);
        let long_file = FileEntry { packed, ..entry("ui/long.txt", &long) };
        let own = FileEntry { changes: true, ..entry("own.cfg", b"new") };
        let now = FileList { build: "A".into(), files: vec![entry("a", b"one"), entry("b", b"b")] };
        let files = vec![entry("a", b"two"), entry("B", b"b"), long_file.clone(), own];
        let coming = FileList { build: "B".into(), files };
        let (base, asked) = pages(vec![
            ("builds/B.json".into(), serde_json::to_vec(&coming).unwrap()),
            (entry("", b"one").sha256, b"one".to_vec()),
            (entry("", b"two").sha256, b"two".to_vec()),
            (entry("", b"b").sha256, b"b".to_vec()),
            (entry("", b"new").sha256, b"new".to_vec()),
            (format!("{}.packed", long_file.sha256), copy),
        ]);
        let (agent, progress) = (server::agent(), Progress::default());
        let all = missing(&now, &game, false, &progress).unwrap();
        fetch(&agent, &base, &game, &all, &progress).unwrap();
        keep_list(&game, &now);
        files::lock(&asked).clear();

        let next = next(&game);
        fs::create_dir_all(&next).unwrap();
        fs::write(next.join("of another build"), "").unwrap();
        let job = Job { base: base.clone(), folder: game.clone(), build: "B".into() };
        let lock = Mutex::new(());
        let progress = Progress::default();
        run(&agent, &job, &lock, &progress).unwrap();
        assert_eq!(fs::read_dir(&next).unwrap().count(), 2, "only what is new");
        assert_eq!(progress.total.load(Ordering::Relaxed), 3 + long_file.cost());
        assert_eq!(progress.done.load(Ordering::Relaxed), 3 + long_file.cost());
        assert_eq!(fs::read(game.join("a")).unwrap(), b"one", "the game stays as it is");
        assert_eq!(files::lock(&asked).len(), 3);
        run(&agent, &job, &lock, &progress).unwrap();
        assert_eq!(files::lock(&asked).len(), 4, "the list alone");

        // One that went bad meanwhile is fetched again.
        fs::write(next.join(entry("", b"two").sha256), b"tw0").unwrap();
        files::lock(&asked).clear();
        let progress = Progress::default();
        let lacking = missing(&coming, &game, false, &progress).unwrap();
        assert_eq!(left(&game, &lacking), 3, "own.cfg");
        take(&game, &lacking);
        files::fits(&game, &lacking).unwrap();
        fetch(&agent, &base, &game, &lacking, &progress).unwrap();
        assert_eq!(fs::read(game.join("a")).unwrap(), b"two");
        assert_eq!(fs::read(game.join("ui/long.txt")).unwrap(), long);
        assert_eq!(files::lock(&asked).len(), 2, "a and own.cfg");
        assert!(missing(&coming, &game, true, &progress).unwrap().is_empty());
        clear(&game);
        assert!(!next.exists());
    }

    #[test]
    fn it_begins_once_and_again_after_a_stop() {
        let job = |build: &str| Job {
            base: "https://example.org".into(),
            folder: "x".into(),
            build: build.into(),
        };
        let mut ahead = Ahead::default();
        assert!(ahead.begin(job("B")) && !ahead.begin(job("B")));
        let first = Arc::clone(&ahead.progress);
        ahead.stop();
        assert!(first.stopped() && ahead.begin(job("B")));
        assert_eq!(ahead.ended(&first, Err(STOPPED.into())), None);
        assert!(ahead.state == State::Getting, "an earlier one ended");
        let second = Arc::clone(&ahead.progress);
        assert_eq!(ahead.ended(&second, Err("why".into())).as_deref(), Some("why"));
        assert!(!ahead.begin(job("B")) && ahead.begin(job("C")));
        let third = Arc::clone(&ahead.progress);
        assert_eq!(ahead.ended(&third, Ok(())), None);
        ahead.stop();
        assert!(ahead.state == State::Done && !ahead.begin(job("C")));
        ahead.reset();
        assert!(ahead.begin(job("C")));
    }
}
