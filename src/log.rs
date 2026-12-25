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

    /// The last lines, `most` bytes of them at the most.
    pub fn last(&self, most: usize) -> String {
        let read = |name| fs::read(self.folder.join(name)).unwrap_or_default();
        let text = [read(BEFORE), read(FILE)].concat();
        end(&String::from_utf8_lossy(&text), most).to_owned()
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

/// The last lines of `text` that fit in `most` bytes.
pub fn end(text: &str, most: usize) -> &str {
    if text.len() <= most {
        return text;
    }
    let from = (text.len() - most..text.len()).find(|at| text.is_char_boundary(*at));
    let last = &text[from.unwrap_or(text.len())..];
    last.split_once('\n').map_or("", |(_, whole)| whole)
}

/// [`clean`] for what leaves this PC: also without every user's folder, the names of the Windows
/// user and the PC, mail addresses, what follows a `?` in a web address, and what looks like a key.
pub fn scrub(text: &str, names: &[&str]) -> String {
    let mut text = without_users(&clean(text, names));
    // The folder's name is often not the user's.
    let folder = std::env::var("USERPROFILE").unwrap_or_default();
    let folder = folder.rsplit(['\\', '/']).find(|part| !part.is_empty()).map(str::to_owned);
    let own = ["USERNAME", "COMPUTERNAME"].into_iter().filter_map(|name| std::env::var(name).ok());
    for name in own.chain(folder).filter(|name| !name.trim().is_empty()) {
        text = replace(&text, &name, "(user)", true);
    }
    text.split_inclusive(char::is_whitespace).map(without_secrets).collect()
}

const LEFT_OUT: &str = "(left out)";
/// Letters and digits in a row that are taken for a key. The names of builds are shorter.
const KEY: usize = 32;

fn without_secrets(word: &str) -> String {
    let (word, space) = word.split_at(word.trim_end().len());
    if word.contains('@') {
        return format!("{LEFT_OUT}{space}");
    }
    let (word, asked) = match word.split_once('?') {
        Some((url, _)) if url.contains("://") => (url, format!("?{LEFT_OUT}")),
        _ => (word, String::new()),
    };
    let in_key = |c: char| c.is_ascii_alphanumeric() || "-_+=".contains(c);
    let mut out = String::new();
    for part in word.split_inclusive(|c| !in_key(c)) {
        let (key, after) = part.split_at(part.trim_end_matches(|c| !in_key(c)).len());
        let mixed = key.contains(|c: char| c.is_ascii_digit())
            && key.contains(|c: char| c.is_ascii_alphabetic());
        out.push_str(if key.len() >= KEY && mixed { LEFT_OUT } else { key });
        out.push_str(after);
    }
    out + &asked + space
}

fn without_users(text: &str) -> String {
    let low = text.to_ascii_lowercase();
    let mut out = String::new();
    let mut from = 0;
    while let Some(at) =
        ["users\\", "users/"].iter().filter_map(|part| low[from..].find(part)).min()
    {
        let name = from + at + "users/".len();
        // A path may have each of its separators twice.
        let start = text.len() - text[name..].trim_start_matches(['\\', '/']).len();
        let rest = &text[start..];
        let end = rest.find(['\\', '/', '"', '\n']).unwrap_or(rest.len());
        let folder = rest[end..].starts_with(['\\', '/']);
        let end = if folder { end } else { rest.find(char::is_whitespace).unwrap_or(end).min(end) };
        out.push_str(&text[from..start]);
        out.push_str("(user)");
        from = start + end;
    }
    out + &text[from..]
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
    let mut names: Vec<&str> = names.iter().copied().filter(|name| !name.is_empty()).collect();
    // One may be the start of another.
    names.sort_by_key(|name| std::cmp::Reverse(name.len()));
    for name in names {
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
    fn nothing_personal_leaves_the_pc() {
        let scrub = |text: &str| scrub(text, &["anna", "anna.b"]);
        assert_eq!(scrub("anna.b and Anna"), "(account) and (account)");
        assert_eq!(
            scrub(r"C:\Users\Zoe Q\x C:\USERS\ZOEQ~1\y"),
            r"C:\Users\(user)\x C:\USERS\(user)\y"
        );
        assert_eq!(
            scrub("in /Users/zoe/x, C:/Users/zoe\nnext"),
            "in /Users/(user)/x, C:/Users/(user)\nnext"
        );
        assert_eq!(scrub(r"C:\\Users\\Zoe\\x"), r"C:\\Users\\(user)\\x");
        let home = std::env::var("USERPROFILE").unwrap();
        let folder = home.rsplit('\\').next().unwrap();
        assert_eq!(scrub(&format!("of {folder}.")), "of (user).");
        let user = std::env::var("USERNAME").unwrap();
        assert_eq!(scrub(&format!("{user}, said {user}")), "(user), said (user)");
        assert_eq!(scrub("mail zoe@example.org now"), "mail (left out) now");
        assert_eq!(
            scrub("https://example.org/a?token=x\tfailed"),
            "https://example.org/a?(left out)\tfailed"
        );
        let key = "0123456789abcdef".repeat(4);
        assert_eq!(scrub(&format!("key={key}, {key}.x")), "(left out), (left out).x");
        let fine =
            "Example plays build STABLE-103-455-A-339046.\nmods/a-hat_v2.tmod: 404 (os error 2)";
        assert_eq!(scrub(fine), fine);
    }

    #[test]
    fn the_end_has_whole_lines() {
        assert_eq!(end("one\ntwo\nthree", 99), "one\ntwo\nthree");
        assert_eq!(end("one\ntwo\nthree", 10), "two\nthree");
        assert_eq!(end("one\ntwo\nthree", 8), "three");
        assert_eq!(end("é\né\né", 4), "é");
        assert_eq!(end("one long line", 4), "");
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
