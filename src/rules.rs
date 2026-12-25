//! The mods that a server does not allow, and which files in the game they are. A mod is known by
//! what is inside it, down to a modpack's mods and their files.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant, SystemTime};

use btt_core::modfile::format::{HeaderReader, manual_decompression};
use serde::{Deserialize, Deserializer};
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::{assign, files, look, mods, share};

/// The most rules that are taken from a server.
const MOST: usize = 2000;
/// The most mods of the hub that rules name.
const HUB_MOST: usize = 100;
/// How long the hub's answer about a mod is good for.
const FRESH: Duration = Duration::from_secs(3600);

const FILE_MAX: u64 = 512 * 1024 * 1024;
const INSIDE_MAX: usize = 100_000;
/// How deep mods are looked for in one another: a modpack, its mods, their files.
const DEPTH: usize = 2;

/// A mod or a file that is not allowed. All that it names has to fit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rule {
    pub name: String,
    pub why: String,
    /// The mod's id on the Mods hub, `owner/name`.
    pub id: Option<String>,
    /// Of a file inside a mod, or of the whole mod.
    pub sha256: Option<String>,
    /// The game's file that it replaces.
    pub path: Option<String>,
}

/// The rules in `launcher.json`. One that cannot be read never makes a wider one.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Rules {
    pub all: Arc<Vec<Rule>>,
    /// How many could not be read.
    pub ignored: usize,
}

impl<'de> Deserialize<'de> for Rules {
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
        let list = match Value::deserialize(from)? {
            Value::Array(list) => list,
            Value::Null => Vec::new(),
            _ => return Ok(Self { ignored: 1, ..Self::default() }),
        };
        let all: Vec<Rule> = list.iter().take(MOST).filter_map(rule).collect();
        Ok(Self { ignored: list.len() - all.len(), all: Arc::new(all) })
    }
}

fn rule(entry: &Value) -> Option<Rule> {
    // Outer none: it is there, but not as it should be.
    let field = |name: &str| match &entry[name] {
        Value::Null => Some(None),
        Value::String(text) => Some(Some(text.trim().to_owned())),
        _ => None,
    };
    let name = field("name")?.filter(|name| !name.is_empty())?;
    let (id, sha256, path) = (field("mod")?, field("sha256")?, field("path")?);
    let sha256 = sha256.map(|hash| hash.to_lowercase());
    let path = path.map(|path| plain(&path));
    let is_hash = |hash: &String| hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit());
    let fits = id.as_ref().is_none_or(|id| share::is_id(id))
        && sha256.as_ref().is_none_or(is_hash)
        && path.as_ref().is_none_or(|path| !path.is_empty())
        && (id.is_some() || sha256.is_some() || path.is_some());
    let why = look::short(&field("why")?.unwrap_or_default(), 120);
    fits.then(|| Rule { name: look::short(&name, 60), why, id, sha256, path })
}

/// A path inside a mod as the game sees it.
fn plain(path: &str) -> String {
    let path = path.trim().replace('\\', "/").to_lowercase();
    let mut parts = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => drop(parts.pop()),
            part => parts.push(part),
        }
    }
    parts.join("/")
}

/// What is inside a mod file.
#[derive(Debug, Default)]
struct Inside {
    /// The path of each file and its hash.
    files: HashSet<(String, String)>,
    paths: HashSet<String>,
    /// The hashes of the files and of the whole mods.
    hashes: HashSet<String>,
}

impl Inside {
    fn breaks(&self, rule: &Rule, hub: &HashMap<String, HashSet<String>>) -> bool {
        let file = match (&rule.sha256, &rule.path) {
            (Some(hash), Some(path)) => self.files.contains(&(path.clone(), hash.clone())),
            (Some(hash), None) => self.hashes.contains(hash),
            (None, Some(path)) => self.paths.contains(path),
            (None, None) => rule.id.is_some(),
        };
        file && rule
            .id
            .as_ref()
            .is_none_or(|id| hub.get(id).is_some_and(|hub| !hub.is_disjoint(&self.hashes)))
    }
}

/// How much more may be read of a mod.
struct Left {
    bytes: u64,
    files: usize,
}

fn inside(name: &str, bytes: &[u8]) -> Result<Inside, String> {
    let mut found = Inside::default();
    let mut left = Left { bytes: 2 * FILE_MAX, files: INSIDE_MAX };
    found.hashes.insert(files::hex(&Sha256::digest(bytes)));
    unpack(name, bytes, DEPTH, &mut left, &mut found)?;
    Ok(found)
}

fn unpack(
    name: &str,
    bytes: &[u8],
    depth: usize,
    left: &mut Left,
    found: &mut Inside,
) -> Result<(), String> {
    let mut take = |path: &str, data: &[u8], left: &mut Left| {
        let over = || "it has too much inside".to_owned();
        left.files = left.files.checked_sub(1).ok_or_else(over)?;
        left.bytes = left.bytes.checked_sub(data.len() as u64).ok_or_else(over)?;
        let (path, hash) = (plain(path), files::hex(&Sha256::digest(data)));
        found.hashes.insert(hash.clone());
        found.paths.insert(path.clone());
        let nested = [".tmod", ".tpack", ".zip"].iter().any(|end| path.ends_with(end));
        found.files.insert((path.clone(), hash));
        if !nested {
            return Ok(());
        }
        match depth.checked_sub(1) {
            Some(depth) => unpack(&path, data, depth, left, found),
            None => Err("it has mods too deep inside".into()),
        }
    };
    if name.to_lowercase().ends_with(".zip") {
        let wrong = |error: zip::result::ZipError| error.to_string();
        let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).map_err(wrong)?;
        if zip.len() > left.files {
            return Err("it has too much inside".into());
        }
        for at in 0..zip.len() {
            let file = zip.by_index(at).map_err(wrong)?;
            if file.is_dir() {
                continue;
            }
            let path = file.name().map_err(wrong)?.into_owned();
            let mut data = Vec::new();
            let most = left.bytes.min(FILE_MAX) + 1;
            file.take(most).read_to_end(&mut data).map_err(|error| error.to_string())?;
            take(&path, &data, left)?;
        }
        return Ok(());
    }
    let mut header = HeaderReader::new(bytes).map_err(|error| error.to_string())?;
    let start = usize::try_from(header.header_size).ok().and_then(|size| bytes.get(size..));
    let body = body(start.ok_or("it is cut short")?)?;
    while let Some(entry) = header.next_entry() {
        let entry = entry.map_err(|error| error.to_string())?;
        let end = entry.offset as usize + entry.size as usize;
        let data = body.get(entry.offset as usize..end).ok_or("it is cut short")?;
        take(&entry.path, data, left)?;
    }
    Ok(())
}

/// The files of a `.tmod` after its header, as Better Trove Tools reads them, but no larger than
/// [`FILE_MAX`].
fn body(packed: &[u8]) -> Result<Vec<u8>, String> {
    let mut body = Vec::new();
    // A mod's stream has no end mark, so the last read is an error with everything there.
    let read = flate2::read::ZlibDecoder::new(packed).take(FILE_MAX + 1).read_to_end(&mut body);
    if body.len() as u64 > FILE_MAX {
        return Err("it has too much inside".into());
    }
    let cut = |error: &std::io::Error| error.kind() == std::io::ErrorKind::UnexpectedEof;
    Ok(match read {
        Err(error) if !cut(&error) => manual_decompression(packed),
        _ => body,
    })
}

type Seen = HashMap<PathBuf, (u64, SystemTime, Arc<Result<Inside, String>>)>;

/// What is inside `file`, read again only when it changed.
fn known(file: &Path) -> Arc<Result<Inside, String>> {
    static SEEN: LazyLock<Mutex<Seen>> = LazyLock::new(Mutex::default);
    let about = fs::metadata(file).and_then(|about| Ok((about.len(), about.modified()?)));
    let (size, changed) = match about {
        Ok(about) => about,
        Err(error) => return Arc::new(Err(error.to_string())),
    };
    let kept = files::lock(&SEEN).get(file).cloned();
    if let Some((_, _, kept)) = kept.filter(|kept| (kept.0, kept.1) == (size, changed)) {
        return kept;
    }
    let read = || {
        if size > FILE_MAX {
            return Err("it is too large".into());
        }
        let bytes = fs::read(file).map_err(|error| error.to_string())?;
        let name = file.file_name().unwrap_or_default().to_string_lossy();
        inside(name.strip_suffix(assign::OFF).unwrap_or(&name), &bytes)
    };
    let read = Arc::new(read());
    files::lock(&SEEN).insert(file.to_owned(), (size, changed, Arc::clone(&read)));
    read
}

/// The SHA-256 of every version of the hub's mods that `rules` name. One that the hub cannot be
/// asked about is left out, and told.
fn of_hub(hub: &str, rules: &[Rule]) -> (HashMap<String, HashSet<String>>, Option<String>) {
    type Kept = HashMap<String, (Instant, HashSet<String>)>;
    static KEPT: LazyLock<Mutex<Kept>> = LazyLock::new(Mutex::default);
    let ids: HashSet<&String> = rules.iter().filter_map(|rule| rule.id.as_ref()).collect();
    let mut all = HashMap::new();
    let mut trouble = (ids.len() > HUB_MOST)
        .then(|| format!("The server names more than {HUB_MOST} mods of the Mods hub."));
    for id in ids.into_iter().take(HUB_MOST) {
        let slot = format!("{hub} {id}");
        let kept = files::lock(&KEPT).get(&slot).cloned();
        let fresh = kept.as_ref().filter(|(at, _)| at.elapsed() < FRESH);
        if let Some((_, hashes)) = fresh {
            all.insert(id.clone(), hashes.clone());
            continue;
        }
        match share::releases(hub, id) {
            Ok(hashes) => {
                files::lock(&KEPT).insert(slot, (Instant::now(), hashes.clone()));
                all.insert(id.clone(), hashes);
            }
            Err(why) => {
                if let Some((_, hashes)) = kept {
                    all.insert(id.clone(), hashes);
                }
                trouble = Some(why);
                // The others would wait as long for nothing.
                break;
            }
        }
    }
    (all, trouble)
}

/// A mod in the game that breaks a rule, and in what words it does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Broken {
    pub file: PathBuf,
    pub name: String,
    pub why: String,
}

/// Which of `files` break a rule, and what kept a rule from being looked at.
pub fn broken(rules: &[Rule], all: &[PathBuf]) -> (Vec<Broken>, Option<String>) {
    broken_at(btt_core::KIWI_API_BASE, rules, all)
}

fn broken_at(hub: &str, rules: &[Rule], all: &[PathBuf]) -> (Vec<Broken>, Option<String>) {
    if rules.is_empty() || all.is_empty() {
        return (Vec::new(), None);
    }
    let (hub, trouble) = of_hub(hub, rules);
    let broken = all.iter().filter_map(|file| {
        let name = file.file_name()?.to_string_lossy();
        let broken = |name: String, why: String| Broken { file: file.clone(), name, why };
        match &*known(file) {
            Ok(inside) => {
                let rule = rules.iter().find(|rule| inside.breaks(rule, &hub))?;
                Some(broken(rule.name.clone(), rule.why.clone()))
            }
            Err(why) => {
                let why = format!("it cannot be checked: {}", why.trim_end_matches('.'));
                Some(broken(name.into_owned(), why))
            }
        }
    });
    (broken.collect(), trouble)
}

/// The mods that the game in `folder` would load from its own folder.
fn loaded(folder: &Path) -> std::io::Result<Vec<PathBuf>> {
    let inside = match fs::read_dir(folder.join("mods")) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        inside => inside?,
    };
    let files = inside.map(|entry| Ok(entry?.path())).collect::<std::io::Result<Vec<_>>>()?;
    let on = |file: &PathBuf| {
        let name = file.to_string_lossy().to_lowercase();
        [".tmod", ".zip", ".tpack"].iter().any(|end| name.ends_with(end)) && file.is_file()
    };
    Ok(files.into_iter().filter(on).collect())
}

/// Turns off the mods of the game in `folder` that break a rule, and returns them.
pub fn enforce(rules: &[Rule], folder: &Path) -> Result<(Vec<Broken>, Option<String>), String> {
    let unread = |error| format!("The mods could not be checked: {error}.");
    let own = loaded(folder).map_err(unread)?;
    let (mut all, trouble) = broken(rules, &own);
    for one in &all {
        turn_off(&one.file).map_err(|error| {
            let name = &one.name;
            format!("{name} is not allowed on this server and could not be turned off: {error}. Close the game first.")
        })?;
    }
    let steam = mods::mine(folder)?.into_iter().filter(|one| one.workshop && one.on);
    let steam: Vec<PathBuf> = steam.map(|one| one.path.into()).collect();
    let (steam, _) = broken(rules, &steam);
    let paths: Vec<String> = steam.iter().map(|one| one.file.display().to_string()).collect();
    mods::turn(folder, &paths, false)?;
    all.extend(steam);
    Ok((all, trouble))
}

fn turn_off(file: &Path) -> std::io::Result<()> {
    let mut off = file.as_os_str().to_owned();
    off.push(assign::OFF);
    // A mod that is there twice, on and off: the one that is on goes over the other.
    fs::rename(file, off)
}

/// What the player is told when mods were turned off before a start.
pub fn told(server: &str, all: &[Broken]) -> String {
    const SHOWN: usize = 4;
    if let [one] = all {
        let why = match one.why.trim_end_matches('.') {
            "" => String::new(),
            why => format!(" ({why})"),
        };
        let name = &one.name;
        return format!("{server} does not allow {name}{why}, so it is off now. Press Play again.");
    }
    let mut names: Vec<String> =
        all.iter().take(SHOWN).map(|one| look::short(&one.name, 30)).collect();
    if all.len() > SHOWN {
        names.push(format!("{} more", all.len() - SHOWN));
    }
    let names = names.join(", ");
    format!(
        "{server} does not allow {names}, so they are off now. The Mods tab says why. Press Play again."
    )
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use btt_core::modfile::format::{OutFile, write_container};
    use serde_json::json;

    use super::*;

    fn hash(body: &[u8]) -> String {
        files::hex(&Sha256::digest(body))
    }

    fn pack(inside: &[(&str, &[u8])]) -> Vec<u8> {
        let mut offset = 0;
        let files: Vec<OutFile> = (0..)
            .zip(inside)
            .map(|(index, (path, data))| {
                let file = OutFile { path, index, offset, data, checksum: 0 };
                offset += data.len().next_multiple_of(4) as u64;
                file
            })
            .collect();
        write_container(1, &[("title", "x")], &files).unwrap()
    }

    fn zipped(inside: &[(&str, &[u8])]) -> Vec<u8> {
        let mut to = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for (path, data) in inside {
            to.start_file(*path, zip::write::SimpleFileOptions::default()).unwrap();
            to.write_all(data).unwrap();
        }
        to.finish().unwrap().into_inner()
    }

    fn rules(list: &Value) -> Rules {
        serde_json::from_value(list.clone()).unwrap()
    }

    fn breaks(rule: Value, name: &str, file: &[u8]) -> bool {
        let mut whole = json!({ "name": "x" });
        whole.as_object_mut().unwrap().extend(rule.as_object().unwrap().clone());
        let rules = rules(&json!([whole]));
        assert_eq!(rules.ignored, 0);
        inside(name, file).unwrap().breaks(&rules.all[0], &HashMap::new())
    }

    #[test]
    fn a_rule_finds_a_file_however_it_is_packed() {
        let mod_file = pack(&[("ui/Hud.swf", b"cheat"), ("ui/b.swf", b"fine")]);
        let zip = zipped(&[("ui/hud.swf", b"cheat"), ("ui/b.swf", b"fine")]);
        let mods = pack(&[("Some.tmod", &mod_file), ("other.tmod", &pack(&[]))]);
        for (name, file) in [("a.tmod", &mod_file), ("a.ZIP", &zip), ("a.tpack", &mods)] {
            assert!(breaks(json!({ "sha256": hash(b"cheat") }), name, file), "{name}");
            assert!(breaks(json!({ "path": "UI\\hud.swf" }), name, file), "{name}");
            let both = |path: &str| json!({ "sha256": hash(b"cheat"), "path": path });
            assert!(breaks(both("ui/hud.swf"), name, file), "{name}");
            assert!(!breaks(both("ui/b.swf"), name, file), "both of one file: {name}");
            assert!(!breaks(json!({ "path": "ui" }), name, file), "{name}");
            assert!(breaks(json!({ "sha256": hash(file) }), name, file), "the whole {name}");
        }
        assert!(breaks(json!({ "sha256": hash(&mod_file) }), "a.tpack", &mods));
        assert!(breaks(json!({ "path": "ui/x" }), "a.tmod", &pack(&[("./b/../ui//X", b"")])));
    }

    #[test]
    fn a_rule_that_cannot_be_read_is_left_out() {
        let hash = "A".repeat(64);
        let list = json!([
            { "name": "One", "why": "Too bright.", "sha256": hash, "path": null },
            { "name": "No aim" },
            { "name": "", "path": "a" },
            { "path": "a" },
            { "name": "x", "sha256": "abc" },
            { "name": "x", "path": "a", "sha256": 5 },
            { "name": "x", "path": "/./" },
            { "name": "x", "mod": "../x" },
            "x",
            { "name": "Hub", "mod": "amy/hat" }
        ]);
        let read = rules(&list);
        assert_eq!((read.all.len(), read.ignored), (2, 8));
        assert_eq!(read.all[0].sha256.as_deref(), Some("a".repeat(64).as_str()));
        assert_eq!(rules(&json!({ "a": 1 })).ignored, 1);
        assert_eq!(rules(&Value::Null), Rules::default());
        let many = vec![json!({ "name": "x", "path": "a" }); MOST + 5];
        assert_eq!(rules(&json!(many)).ignored, 5);
    }

    #[test]
    fn a_mod_of_the_hub_is_known_by_its_versions() {
        let list = json!([{ "name": "Hat", "mod": "amy/hat" },
            { "name": "Part", "mod": "amy/hat", "path": "ui/a" }]);
        let rules = rules(&list);
        let file = pack(&[("ui/b", b"b")]);
        let inside = inside("a.tmod", &file).unwrap();
        let hub = |hash: String| HashMap::from([("amy/hat".to_owned(), HashSet::from([hash]))]);
        assert!(inside.breaks(&rules.all[0], &hub(hash(&file))));
        assert!(!inside.breaks(&rules.all[0], &hub(hash(b"other"))));
        assert!(!inside.breaks(&rules.all[0], &HashMap::new()), "the hub did not answer");
        assert!(!inside.breaks(&rules.all[1], &hub(hash(&file))), "all of it has to fit");
    }

    #[test]
    fn a_harmful_file_is_no_mod() {
        let file = pack(&[("a", b"aaaa")]);
        for cut in [0, 5, 12, file.len() - 12] {
            assert!(inside("a.tmod", &file[..cut]).is_err(), "{cut}");
        }
        let mut long = file.clone();
        long[..8].copy_from_slice(&u64::MAX.to_le_bytes());
        assert!(inside("a.tmod", &long).is_err());
        assert!(inside("a.zip", b"PK").is_err());
        let mut deep = file;
        for _ in 0..DEPTH + 1 {
            deep = pack(&[("in.tmod", &deep)]);
        }
        assert!(inside("a.tpack", &deep).is_err());
        let mut left = Left { bytes: 100, files: 1 };
        let two = pack(&[("a", b""), ("b", b"")]);
        assert!(unpack("a.tmod", &two, 1, &mut left, &mut Inside::default()).is_err());
        let mut left = Left { bytes: 100, files: 9 };
        let zip = zipped(&[("a", &[0; 101])]);
        assert!(unpack("a.zip", &zip, 1, &mut left, &mut Inside::default()).is_err());
    }

    #[test]
    fn a_stream_with_an_end_and_one_that_is_packed_are_read() {
        let mut packed = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::best());
        packed.write_all(&[7; 50_000]).unwrap();
        let packed = packed.finish().unwrap();
        assert_eq!(body(&packed), Ok(vec![7; 50_000]));
        assert_eq!(
            body(&btt_core::modfile::format::compress_stored(b"hat!")),
            Ok(b"hat!".to_vec())
        );
    }

    #[test]
    fn mods_that_break_a_rule_are_turned_off_and_named() {
        let dir = tempfile::tempdir().unwrap();
        let mods = dir.path().join("mods");
        fs::create_dir(&mods).unwrap();
        let put = |name: &str, file: &[u8]| fs::write(mods.join(name), file).unwrap();
        put("good.tmod", &pack(&[("a", b"a")]));
        put("bad.tmod", &pack(&[("ui/a", b"a")]));
        put("bad.tmod.disabled", b"older");
        put("off.tmod.disabled", &pack(&[("ui/a", b"a")]));
        put("broken.zip", b"nothing");
        let list = json!([{ "name": "Bad", "why": "It cheats.", "path": "ui/a" }]);
        let (mut all, trouble) = enforce(&rules(&list).all, dir.path()).unwrap();
        all.sort_by(|a, b| a.name.cmp(&b.name));
        assert_eq!(trouble, None);
        assert_eq!(all.len(), 2, "{all:?}");
        let said = told("Example", &all[..1]);
        assert_eq!(
            said,
            "Example does not allow Bad (It cheats), so it is off now. Press Play again."
        );
        assert!(all[1].why.starts_with("it cannot be checked"));
        for (name, there) in [("good.tmod", true), ("bad.tmod", false), ("broken.zip", false)] {
            assert_eq!(mods.join(name).exists(), there, "{name}");
        }
        assert!(mods.join("bad.tmod.disabled").exists());
        assert_eq!(enforce(&rules(&list).all, dir.path()).unwrap().0, []);
        assert_eq!(told("X", &vec![all[0].clone(); 9]).matches("Bad").count(), 4);
    }
}
