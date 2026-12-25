//! The launcher's log, for help requests: what it did and what went wrong, without login names.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

pub const FILE: &str = "launcher.log";
/// The log before this one.
pub const BEFORE: &str = "launcher.before.log";

const MOST: u64 = 256 * 1024;
const ERROR: &str = " error: ";
/// How many of the last errors [`Log::errors`] gives.
const ERRORS: usize = 5;

pub struct Log {
    folder: PathBuf,
}

impl Log {
    pub fn new(own: &Path) -> Self {
        Self { folder: own.to_owned() }
    }

    /// Writes a line down. `names` are the login names to leave out of it.
    pub fn say(&self, words: &str, names: &[&str]) {
        self.write(" ", words, names);
    }

    pub fn error(&self, words: &str, names: &[&str]) {
        self.write(ERROR, words, names);
    }

    /// A log that cannot be written stops nothing.
    fn write(&self, kind: &str, words: &str, names: &[&str]) {
        let file = self.folder.join(FILE);
        if fs::metadata(&file).is_ok_and(|about| about.len() > MOST) {
            let _ = fs::rename(&file, self.folder.join(BEFORE));
        }
        let words = clean(words, names).split_whitespace().collect::<Vec<_>>().join(" ");
        let now = chrono::Local::now().format("%Y-%m-%d %H:%M:%S%:z");
        let _ = fs::create_dir_all(&self.folder);
        if let Ok(mut to) = OpenOptions::new().create(true).append(true).open(file) {
            let _ = to.write_all(format!("{now}{kind}{words}\n").as_bytes());
        }
    }

    /// The last errors, the newest at the end.
    pub fn errors(&self) -> Vec<String> {
        let read = |name| fs::read(self.folder.join(name)).unwrap_or_default();
        let text = [read(BEFORE), read(FILE)].concat();
        let text = String::from_utf8_lossy(&text);
        let mut last: Vec<String> =
            text.lines().rev().filter(|line| line.contains(ERROR)).map(str::to_owned).collect();
        last.truncate(ERRORS);
        last.reverse();
        last
    }
}

/// `text` without the login names `names`, the accounts' folders, which are named after them, and
/// the Windows user's folder.
pub fn clean(text: &str, names: &[&str]) -> String {
    let mut text = text.to_owned();
    for (folder, short) in [("LOCALAPPDATA", "%LOCALAPPDATA%"), ("USERPROFILE", "%USERPROFILE%")] {
        if let Some(path) = std::env::var(folder).ok().filter(|path| path.len() > 3) {
            text = replace(&text, &path, short, false);
        }
    }
    text = without_folders(&text);
    for name in names.iter().filter(|name| !name.is_empty()) {
        text = replace(&text, name, "(account)", true);
    }
    text
}

fn without_folders(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = ["Accounts\\", "Accounts/"].iter().filter_map(|part| rest.find(part)).min()
    {
        let (before, after) = rest.split_at(at + "Accounts/".len());
        out.push_str(before);
        out.push_str("(account)");
        let end = after.find(['\\', '/']).unwrap_or(after.len());
        rest = after
            .find(" game")
            .filter(|name| *name < end)
            .map_or(&after[end..], |name| &after[name + " game".len()..]);
    }
    out + rest
}

/// `text` with `new` for each `old`, whatever its case; `whole` leaves alone what is only part of a
/// longer word.
fn replace(text: &str, old: &str, new: &str, whole: bool) -> String {
    let mut out = String::new();
    let mut rest = text;
    let mut last = None;
    while let Some(first) = rest.chars().next() {
        let head = rest.get(..old.len()).filter(|head| head.to_lowercase() == old.to_lowercase());
        let next = head.and_then(|_| rest[old.len()..].chars().next());
        let word = |c: Option<char>| c.is_some_and(char::is_alphanumeric);
        if head.is_some() && !(whole && (word(last) || word(next))) {
            out.push_str(new);
            last = rest[..old.len()].chars().last();
            rest = &rest[old.len()..];
        } else {
            out.push(first);
            last = Some(first);
            rest = &rest[first.len_utf8()..];
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn login_names_stay_out() {
        let clean = |text| clean(text, &["Anna.B", "x"]);
        assert_eq!(clean("The game of anna.b crashed."), "The game of (account) crashed.");
        assert_eq!(clean("next x, exit"), "next (account), exit");
        assert_eq!(
            clean(r"D:\G\Accounts\some%20one game\mods\a.tmod cannot be written"),
            r"D:\G\Accounts\(account)\mods\a.tmod cannot be written"
        );
        assert_eq!(clean("in D:/G/Accounts/zoe game."), "in D:/G/Accounts/(account).");
        assert_eq!(clean("Ünï x"), "Ünï (account)");
        let home = std::env::var("USERPROFILE").unwrap();
        assert_eq!(clean(&format!(r"{home}\Desktop")), r"%USERPROFILE%\Desktop");
    }

    #[test]
    fn a_full_log_makes_room_and_keeps_the_one_before() {
        let own = tempfile::tempdir().unwrap();
        let log = Log::new(own.path());
        assert!(log.errors().is_empty());
        for number in 0..7 {
            log.error(&format!("number\n{number}"), &[]);
        }
        log.say("fine", &[]);
        let errors = log.errors();
        assert_eq!(errors.len(), 5);
        assert!(errors[0].ends_with(" error: number 2") && errors[4].ends_with("number 6"));
        fs::write(own.path().join(FILE), vec![b'-'; MOST as usize + 1]).unwrap();
        log.error("after", &[]);
        assert!(fs::metadata(own.path().join(BEFORE)).unwrap().len() > MOST);
        assert!(fs::metadata(own.path().join(FILE)).unwrap().len() < 100);
        assert_eq!(log.errors().len(), 1);
    }
}
