//! `libretrv:` links, with which a web page names a modpack or mods on the Mods hub. A link is
//! never trusted: it names those by id alone, nothing is asked or fetched before the player says
//! yes, and nothing is added before the player has seen it.
//!
//! `libretrv:pack/<owner>/<name>` is a modpack. `libretrv:mods/<code>` is what a share code has
//! after its `TRV-MODS-1:`, with `-` for `+`, `_` for `/` and no `=` at the end.

use std::ffi::OsString;
use std::fs;
use std::io::{self, Read};
use std::path::Path;

use iced::widget::{Column, center, column, container, mouse_area, opaque, row, scrollable, space};
use iced::{Alignment, Color, Length};
use winreg::RegKey;
use winreg::enums::HKEY_CURRENT_USER;

use crate::app;
use crate::keys;
use crate::look::{self, strong, words};
use crate::mods::Variant;
use crate::share;
use crate::view::{Part, plain, plain_as, steady};

const ASKED: &str = "--link";
const SCHEME: &str = "libretrv:";

/// Where Windows looks up the scheme for this user alone.
pub const CLASS: &str = r"Software\Classes\libretrv";
const COMMAND: &str = r"shell\open\command";

/// The longest link. Browsers hand no longer ones to a program.
const LONGEST: usize = 2000;
const NAME_LONGEST: usize = 64;

/// The file that hands a link to the launcher that runs, and the one it is written to first.
pub const FILES: [&str; 2] = ["link", "link.new"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Link {
    Pack(String),
    /// A share code, and the ids of the mods in it.
    Mods(String, Vec<String>),
}

impl Link {
    /// The link as it was opened.
    pub fn written(&self) -> String {
        match self {
            Self::Pack(id) => format!("{SCHEME}pack/{id}"),
            Self::Mods(code, _) => format!("{SCHEME}mods/{}", share::for_link(code)),
        }
    }
}

fn is_name(name: &str) -> bool {
    let fits = |byte: u8| byte.is_ascii_alphanumeric() || b"-_.".contains(&byte);
    (1..=NAME_LONGEST).contains(&name.len()) && !name.starts_with('.') && name.bytes().all(fits)
}

fn is_id(id: &str) -> bool {
    id.split_once('/').is_some_and(|(owner, name)| is_name(owner) && is_name(name))
}

fn read(link: &str) -> Option<Link> {
    let link = link.strip_prefix(SCHEME).filter(|_| link.len() <= LONGEST)?;
    if let Some(id) = link.strip_prefix("pack/") {
        return is_id(id).then(|| Link::Pack(id.to_owned()));
    }
    let code = link.strip_prefix("mods/")?;
    if !code.bytes().all(|byte| byte.is_ascii_alphanumeric() || b"-_".contains(&byte)) {
        return None;
    }
    let (code, ids) = share::of_link(code)?;
    ids.iter().all(|id| is_id(id)).then_some(Link::Mods(code, ids))
}

/// The link that Windows started the program with. Whatever follows it was not put there by the
/// launcher, so then there is no link in it, and nothing else in the arguments counts.
pub fn asked(mut args: impl Iterator<Item = OsString>) -> Option<String> {
    if args.next()? != ASKED {
        return None;
    }
    let link = args.next().and_then(|link| link.into_string().ok()).unwrap_or_default();
    let whole = args.next().is_none() && link.len() <= LONGEST;
    Some(if whole { link } else { String::new() })
}

/// Leaves `link` for the launcher that runs, or for this one once it does.
pub fn hand_over(own: &Path, link: &str) -> io::Result<()> {
    let [file, new] = FILES.map(|name| own.join(name));
    fs::create_dir_all(own)?;
    fs::write(&new, link)?;
    fs::rename(new, file)
}

/// The link that was left; an error for one that is not for this launcher.
pub fn take(own: &Path) -> Option<Result<Link, ()>> {
    let path = own.join(FILES[0]);
    let mut link = Vec::new();
    fs::File::open(&path).ok()?.take(LONGEST as u64 + 1).read_to_end(&mut link).ok()?;
    let _ = fs::remove_file(path);
    Some(str::from_utf8(&link).ok().and_then(read).ok_or(()))
}

fn command(home: &Path) -> String {
    format!("\"{}\" {ASKED} \"%1\"", home.display())
}

/// Lets Windows open the links with the installed launcher, `home`.
pub fn register(class: &str, home: &Path) -> io::Result<()> {
    let (class, _) = RegKey::predef(HKEY_CURRENT_USER).create_subkey(class)?;
    class.set_value("", &"URL:LibreTRV Launcher")?;
    class.set_value("URL Protocol", &"")?;
    class.create_subkey(COMMAND)?.0.set_value("", &command(home))
}

/// Ends that, unless another program has taken the links over.
pub fn unregister(class: &str, home: &Path) -> io::Result<()> {
    let user = RegKey::predef(HKEY_CURRENT_USER);
    let opens = user.open_subkey(format!(r"{class}\{COMMAND}"));
    let opens = opens.and_then(|key| key.get_value::<String, _>(""));
    if opens.is_ok_and(|opens| opens == command(home)) {
        return user.delete_subkey_all(class);
    }
    Ok(())
}

/// What the window asks about a link.
pub enum Page {
    /// It is not for this launcher.
    Bad,
    NoGame,
    Asks(Link),
    /// The Mods hub is asked about this modpack.
    Looking(String),
    Pack(String, Vec<Variant>),
    Failed(String),
}

#[derive(Clone)]
pub enum Message {
    Yes,
    No,
    /// What the Mods hub has of the modpack with this id.
    Found(String, Result<Vec<Variant>, String>),
    /// Adds this variant of the modpack.
    Get(String),
}

fn say(message: Message) -> app::Message {
    app::Message::Link(message)
}

/// `ready` is whether a modpack can be added now.
pub fn view(page: &Page, ready: bool) -> Part<'_> {
    let line = |text| words(text, 15.0, look::INK);
    let title = |text| strong(text, 20.0);
    let close = |label| row![plain(label, Some(say(Message::No)))];
    let (inside, buttons) = match page {
        Page::Bad => (column![line(t!("link.the_link_cannot_be_used"))], close(t!("view.close"))),
        Page::NoGame => (column![line(t!("link.install_the_game_first"))], close(t!("view.close"))),
        Page::Failed(why) => {
            (column![words(why.as_str(), 15.0, look::BAD)], close(t!("view.close")))
        }
        Page::Asks(link) => {
            let what = match link {
                Link::Pack(name) => t!("link.get_the_pack", name),
                Link::Mods(_, ids) => {
                    let names = look::short(&ids.join(", "), 400);
                    let said = many!(ids.len(), "link.get_the_mods", count = ids.len(), names);
                    said.replace("....", "...")
                }
            };
            let inside = column![
                title(t!("link.a_web_page_asks")),
                words(what, 15.0, look::INK),
                words(t!("link.nothing_is_added_until"), 14.0, look::INK_2),
            ];
            let yes = plain_as("yes".into(), t!("link.yes"), Some(say(Message::Yes)));
            (inside, row![yes, plain(t!("link.no"), Some(say(Message::No)))])
        }
        Page::Looking(name) => (
            column![
                strong(t!("link.pack", name), 20.0),
                words(t!("share.asking_the_mods_hub"), 15.0, look::INK_2)
            ],
            close(t!("view.cancel")),
        ),
        Page::Pack(name, variants) => {
            let each = variants.iter().map(|variant| {
                let count = many!(variant.mods, "mods_view.pack_of", count = variant.mods);
                let about = column![
                    strong(format!("{}, {count}", variant.label), 15.0),
                    words(variant.titles.join(", "), 13.0, look::INK_2),
                ];
                let press = ready.then(|| say(Message::Get(variant.name.clone())));
                let get = steady(t!("link.get_it"), press);
                let line = row![about.width(Length::Fill), get].spacing(16);
                container(line.align_y(Alignment::Center)).padding([8, 14]).style(look::card).into()
            });
            let each = Column::with_children(each).spacing(6);
            let each = scrollable(each.padding(iced::Padding::from([4, 4]).right(16)));
            let each = container(each.style(look::scroll)).max_height(300);
            (column![strong(t!("link.pack", name), 20.0), each], close(t!("view.cancel")))
        }
    };
    let card = column![inside.spacing(10), space().height(8), buttons.spacing(10)];
    let card = container(card.spacing(6))
        .id(keys::OVER)
        .padding(24)
        .width(Length::Fixed(560.0))
        .style(look::dialog);
    let dim = |_: &iced::Theme| look::painted(Color { a: 0.65, ..Color::BLACK });
    opaque(mouse_area(center(opaque(card)).padding(24).style(dim)))
}

#[cfg(test)]
pub mod tests {
    use super::*;

    fn args(all: &[&str]) -> Option<String> {
        asked(all.iter().map(OsString::from))
    }

    #[test]
    fn a_link_names_a_pack_or_mods() {
        let pack = Link::Pack("amy/Red-hats_2".into());
        assert_eq!(pack.written(), "libretrv:pack/amy/Red-hats_2");
        assert_eq!(read(&pack.written()), Some(pack));
        let (code, link) = share::tests::linked(&["amy/hat", "Bob/red.cap"]);
        let ids = vec!["amy/hat".to_owned(), "Bob/red.cap".to_owned()];
        let mods = Link::Mods(code, ids);
        assert_eq!(mods.written(), link);
        assert_eq!(read(&link), Some(mods));
    }

    #[test]
    fn a_link_does_nothing_else() {
        let long = format!("libretrv:pack/amy/{}", "a".repeat(NAME_LONGEST + 1));
        let many: Vec<String> = (0..80).map(|n| format!("amy/a-long-name-{n}")).collect();
        let many: Vec<&str> = many.iter().map(String::as_str).collect();
        let (_, too_long) = share::tests::linked(&many);
        assert!(too_long.len() > LONGEST);
        for bad in [
            "",
            "libretrv:",
            "libretrv:play",
            "libretrv:play/amy/hat",
            "libretrv:signin/amy/hat",
            "libretrv://pack/amy/hat",
            "LIBRETRV:pack/amy/hat",
            " libretrv:pack/amy/hat",
            "libretrv:pack/amy/hat ",
            "libretrv:pack/amy/hat\n",
            "libretrv:pack/amy",
            "libretrv:pack/amy/",
            "libretrv:pack/amy/hat/more",
            "libretrv:pack/../hat",
            "libretrv:pack/amy/..",
            "libretrv:pack/amy/.hat",
            "libretrv:pack/amy/h%61t",
            "libretrv:pack/amy/hat?variant=x",
            "libretrv:pack/amy/hat#x",
            "libretrv:pack/amy\\hat",
            "libretrv:pack/C:/hat",
            "libretrv:pack/https://example.org/x.tmod",
            "libretrv:pack/\u{430}my/hat",
            "libretrv:mods/",
            "libretrv:mods/TRV-MODS-1:AAAA",
            "libretrv:mods/AAAA",
            "https://example.org/x.tmod",
            &long,
            &too_long,
        ] {
            assert_eq!(read(bad), None, "{bad}");
        }
        for id in ["amy/a b", "amy/\u{202e}hat", "amy/hat?x", "amy/../x"] {
            let link = share::tests::linked(&[id]).1;
            assert_eq!(read(&link), None, "{id}");
        }
    }

    #[test]
    fn only_a_link_alone_is_taken_from_the_arguments() {
        let link = "libretrv:pack/amy/hat";
        assert_eq!(args(&[]), None);
        assert_eq!(args(&["--uninstall"]), None);
        assert_eq!(args(&["--uninstall", ASKED, link]), None);
        assert_eq!(args(&[ASKED, link]).as_deref(), Some(link));
        for more in [&[ASKED][..], &[ASKED, link, "--uninstall"], &[ASKED, link, "x", "y"]] {
            assert_eq!(args(more).as_deref(), Some(""), "it is no link");
        }
        assert_eq!(args(&[ASKED, &"a".repeat(LONGEST + 1)]).as_deref(), Some(""));
    }

    #[test]
    fn a_link_is_handed_over_once() {
        let all = tempfile::tempdir().unwrap();
        let own = all.path().join("own");
        assert_eq!(take(&own), None);
        hand_over(&own, "libretrv:pack/amy/one").unwrap();
        hand_over(&own, "libretrv:pack/amy/hat").unwrap();
        assert_eq!(take(&own), Some(Ok(Link::Pack("amy/hat".into()))));
        assert_eq!(take(&own), None);
        assert!(fs::read_dir(&own).unwrap().next().is_none());
        for bad in [&b"libretrv:play"[..], b"\xff", &[b'a'; 100_000], b""] {
            fs::write(own.join(FILES[0]), bad).unwrap();
            assert_eq!(take(&own), Some(Err(())));
        }
    }
}
