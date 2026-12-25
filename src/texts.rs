//! What the player reads, in every language: one file each in `texts`, with the same keys.
//!
//! `t!("view.play")` is a text, `t!("view.ready_as", name = label)` one with its `{name}` filled
//! in, and `many!(count, "mods_view.updates", count)` the form for that many of the ones that `|`
//! parts. `^` in Thai, which has no spaces between words, is where a line may break.

use std::collections::HashMap;
use std::fmt::Display;
use std::sync::OnceLock;

use serde::{Deserialize, Deserializer, Serialize};
use winreg::RegKey;
use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};

macro_rules! t {
    ($key:literal) => { $crate::texts::plain($key) };
    ($key:literal, $($name:ident $(= $value:expr)?),+ $(,)?) => {
        $crate::texts::filled($crate::texts::plain($key), &[$((stringify!($name), &t!(@ $name $(= $value)?))),+])
    };
    (@ $name:ident) => { $name };
    (@ $name:ident = $value:expr) => { $value };
}

macro_rules! many {
    ($many:expr, $key:literal, $($name:ident $(= $value:expr)?),+ $(,)?) => {
        $crate::texts::filled($crate::texts::form($key, $many), &[$((stringify!($name), &t!(@ $name $(= $value)?))),+])
    };
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Language {
    #[serde(rename = "en")]
    English,
    #[serde(rename = "de")]
    German,
    #[serde(rename = "es")]
    Spanish,
    #[serde(rename = "fr")]
    French,
    #[serde(rename = "ja")]
    Japanese,
    #[serde(rename = "ko")]
    Korean,
    #[serde(rename = "pt-PT")]
    Portuguese,
    #[serde(rename = "ru")]
    Russian,
    #[serde(rename = "th")]
    Thai,
    #[serde(rename = "zh-CN")]
    Chinese,
}

use Language::{
    Chinese, English, French, German, Japanese, Korean, Portuguese, Russian, Spanish, Thai,
};

pub const ALL: [Language; 10] =
    [German, English, Spanish, French, Portuguese, Russian, Thai, Chinese, Japanese, Korean];

impl Language {
    /// What its speakers call it.
    pub fn name(self) -> &'static str {
        match self {
            English => "English",
            German => "Deutsch",
            Spanish => "Español",
            French => "Français",
            Japanese => "日本語",
            Korean => "한국어",
            Portuguese => "Português",
            Russian => "Русский",
            Thai => "ไทย",
            Chinese => "简体中文",
        }
    }

    /// The font of Windows that draws it as its readers expect.
    pub fn font(self) -> &'static str {
        match self {
            Japanese => "Yu Gothic UI",
            Korean => "Malgun Gothic",
            Thai => "Leelawadee UI",
            Chinese => "Microsoft YaHei UI",
            _ => "Segoe UI",
        }
    }

    fn file(self) -> &'static str {
        match self {
            English => include_str!("texts/en.txt"),
            German => include_str!("texts/de.txt"),
            Spanish => include_str!("texts/es.txt"),
            French => include_str!("texts/fr.txt"),
            Japanese => include_str!("texts/ja.txt"),
            Korean => include_str!("texts/ko.txt"),
            Portuguese => include_str!("texts/pt-PT.txt"),
            Russian => include_str!("texts/ru.txt"),
            Thai => include_str!("texts/th.txt"),
            Chinese => include_str!("texts/zh-CN.txt"),
        }
    }

    fn texts(self) -> &'static Texts {
        static TEXTS: [OnceLock<Texts>; ALL.len()] = [const { OnceLock::new() }; ALL.len()];
        TEXTS[self as usize].get_or_init(|| read(self))
    }

    /// Which form of a text is for `many`.
    fn form(self, many: i64) -> usize {
        match self {
            French => usize::from(many > 1),
            Japanese | Korean | Thai | Chinese => 0,
            Russian => match (many % 10, many % 100) {
                (1, last) if last != 11 => 0,
                (2..=4, last) if !(12..=14).contains(&last) => 1,
                _ => 2,
            },
            _ => usize::from(many != 1),
        }
    }

    /// The language of a Windows tag such as `pt-BR`; one that is not here reads English.
    fn of_tag(tag: &str) -> Self {
        match tag.split('-').next().unwrap_or_default().to_lowercase().as_str() {
            "de" => German,
            "es" => Spanish,
            "fr" => French,
            "ja" => Japanese,
            "ko" => Korean,
            "pt" => Portuguese,
            "ru" => Russian,
            "th" => Thai,
            "zh" => Chinese,
            _ => English,
        }
    }

    /// The same for a Windows language number, whose low ten bits are the language.
    fn of_number(number: u32) -> Self {
        match number & 0x3ff {
            0x04 => Chinese,
            0x07 => German,
            0x0a => Spanish,
            0x0c => French,
            0x11 => Japanese,
            0x12 => Korean,
            0x16 => Portuguese,
            0x19 => Russian,
            0x1e => Thai,
            _ => English,
        }
    }

    /// The language that Windows shows itself in: the one its user chose, or else the one it was
    /// installed with.
    pub fn of_windows() -> Self {
        let chosen = RegKey::predef(HKEY_CURRENT_USER)
            .open_subkey(r"Control Panel\Desktop")
            .and_then(|key| key.get_value::<Vec<String>, _>("PreferredUILanguages"));
        if let Some(tag) = chosen.ok().as_ref().and_then(|tags| tags.first()) {
            return Self::of_tag(tag);
        }
        let first = RegKey::predef(HKEY_LOCAL_MACHINE)
            .open_subkey(r"SYSTEM\CurrentControlSet\Control\Nls\Language")
            .and_then(|key| key.get_value::<String, _>("InstallLanguage"));
        let number = first.ok().and_then(|number| u32::from_str_radix(&number, 16).ok());
        number.map_or(English, Self::of_number)
    }
}

/// A language as the settings have it; none when this launcher does not know it.
pub fn known<'de, D: Deserializer<'de>>(given: D) -> Result<Option<Language>, D::Error> {
    let given = serde_json::Value::deserialize(given)?;
    Ok(serde_json::from_value(given).ok())
}

type Texts = HashMap<String, &'static str>;

fn read(language: Language) -> Texts {
    let mut section = "";
    let mut texts = Texts::new();
    for line in language.file().lines() {
        if let Some(name) = line.strip_prefix('[').and_then(|line| line.strip_suffix(']')) {
            section = name;
        } else if let Some((key, text)) = line.split_once(" = ") {
            let text = match language {
                Thai => String::leak(text.replace('^', "\u{200b}")),
                _ => text,
            };
            texts.insert(format!("{section}.{key}"), text);
        }
    }
    texts
}

#[cfg(not(test))]
mod now {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::{ALL, Language};

    static NOW: AtomicUsize = AtomicUsize::new(Language::English as usize);

    pub fn speak(language: Language) {
        NOW.store(language as usize, Ordering::Relaxed);
    }

    pub fn language() -> Language {
        let now = NOW.load(Ordering::Relaxed);
        ALL.into_iter().find(|one| *one as usize == now).unwrap_or(Language::English)
    }
}

/// Each test has a language of its own.
#[cfg(test)]
mod now {
    use std::cell::Cell;

    use super::Language;

    thread_local! {
        static NOW: Cell<Language> = const { Cell::new(Language::English) };
    }

    pub fn speak(language: Language) {
        NOW.set(language);
    }

    pub fn language() -> Language {
        NOW.get()
    }
}

pub use now::{language, speak};

/// Speaks `picked`, or as Windows does.
pub fn pick(picked: Option<Language>) {
    speak(picked.unwrap_or_else(Language::of_windows));
}

pub fn plain(key: &str) -> &'static str {
    let texts = language().texts();
    texts.get(key).unwrap_or_else(|| panic!("there is no text {key}"))
}

pub fn form(key: &str, many: impl TryInto<i64>) -> &'static str {
    let form = language().form(many.try_into().unwrap_or(i64::MAX));
    plain(key).split('|').nth(form).unwrap_or_else(|| panic!("{key} lacks a form"))
}

/// `text` with every `{name}` filled in. What is filled in is not looked through again.
pub fn filled(text: &str, with: &[(&str, &dyn Display)]) -> String {
    let mut out = String::with_capacity(text.len() + 32);
    let mut rest = text;
    while let Some((before, after)) = rest.split_once('{') {
        let (name, after) = after.split_once('}').unwrap_or((after, ""));
        out.push_str(before);
        if let Some((_, value)) = with.iter().find(|(known, _)| *known == name) {
            out.push_str(&value.to_string());
        }
        rest = after;
    }
    out + rest
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};
    use std::fs;

    use super::*;

    fn names(text: &str) -> BTreeSet<&str> {
        let parts = text.split('{').skip(1);
        parts.map(|part| part.split_once('}').expect("a { without }").0).collect()
    }

    /// The keys that the code asks for, and whether for a form.
    fn asked() -> BTreeMap<String, bool> {
        let mut asked = BTreeMap::new();
        for file in fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/src")).unwrap() {
            let path = file.unwrap().path();
            if path.extension().is_none_or(|end| end != "rs") || path.ends_with("texts.rs") {
                continue;
            }
            let code = fs::read_to_string(&path).unwrap();
            for (at, _) in code.match_indices("t!(").chain(code.match_indices("many!(")) {
                let before = code[..at].chars().next_back();
                if before.is_some_and(|c| c.is_alphanumeric() || c == '_') {
                    continue;
                }
                let is_form = code[at..].starts_with("many!(");
                let call = &code[at..];
                let key = call.split('"').nth(1).unwrap();
                asked.insert(key.to_owned(), is_form);
            }
        }
        asked
    }

    #[test]
    fn every_language_has_every_text() {
        let asked = asked();
        let english = read(English);
        let known: BTreeSet<&String> = english.keys().collect();
        let missing: Vec<_> = asked.keys().filter(|key| !known.contains(key)).collect();
        assert!(missing.is_empty(), "asked for, but there is no text: {missing:?}");
        let idle: Vec<_> = known.iter().filter(|key| !asked.contains_key(**key)).collect();
        assert!(idle.is_empty(), "never asked for: {idle:?}");
        let mut wrong = Vec::new();
        for language in ALL {
            let file = language.file();
            let texts = read(language);
            let lines = file.lines().filter(|line| line.contains(" = ")).count();
            if lines != texts.len() {
                wrong.push(format!("{language:?}: a key is there twice"));
            }
            for line in file.lines().filter(|line| !line.is_empty() && !line.starts_with('[')) {
                if !line.split_once(" = ").is_some_and(|(_, text)| !text.trim().is_empty()) {
                    wrong.push(format!("{language:?}: {line:?} is no text"));
                }
            }
            if file.contains(['\u{2013}', '\u{2014}', '\r', '\t']) {
                wrong.push(format!("{language:?}: a character that is not used"));
            }
            for (key, given) in &english {
                let Some(text) = texts.get(key) else {
                    wrong.push(format!("{language:?} lacks {key}"));
                    continue;
                };
                let forms: Vec<&str> = text.split('|').collect();
                let most = if asked[key] { (0..200).map(|n| language.form(n)).max() } else { None };
                if forms.len() != most.map_or(1, |most| most + 1) {
                    wrong.push(format!("{language:?}: {key} has {} forms", forms.len()));
                }
                // The form for one may leave out how many there are.
                let full = names(given);
                let least = |at: usize| !(asked[key] && at == 0 && language != Russian);
                for (at, form) in forms.iter().enumerate() {
                    let mut has = names(form);
                    if !least(at) && forms.len() > 1 && full.contains("count") {
                        has.insert("count");
                    }
                    if has != full {
                        wrong.push(format!("{language:?}: {key} fills in {has:?}, not {full:?}"));
                    }
                }
            }
            for key in texts.keys().filter(|key| !english.contains_key(*key)) {
                wrong.push(format!("{language:?}: {key} is not in English"));
            }
        }
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    }

    #[test]
    fn many_have_their_form() {
        let forms = |language: Language| [0, 1, 2, 5, 11, 21, 22, 112].map(|n| language.form(n));
        assert_eq!(forms(English), [1, 0, 1, 1, 1, 1, 1, 1]);
        assert_eq!(forms(French), [0, 0, 1, 1, 1, 1, 1, 1]);
        assert_eq!(forms(Russian), [2, 0, 1, 2, 2, 0, 1, 2]);
        assert_eq!(forms(Thai), [0; 8]);
    }

    #[test]
    fn what_is_filled_in_stays_as_it_is() {
        let with: [(&str, &dyn Display); 2] = [("name", &"{why}"), ("why", &7)];
        assert_eq!(filled("{name} and {why}.", &with), "{why} and 7.");
    }

    #[test]
    fn it_speaks_as_windows() {
        for (tag, language) in [
            ("en-US", English),
            ("pt-BR", Portuguese),
            ("zh-Hans-CN", Chinese),
            ("DE", German),
            ("nl-NL", English),
            ("", English),
        ] {
            assert_eq!(Language::of_tag(tag), language, "{tag}");
        }
        for (number, language) in [(0x0409, English), (0x0816, Portuguese), (0x0413, English)] {
            assert_eq!(Language::of_number(number), language, "{number:x}");
        }
    }
}
