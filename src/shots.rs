//! The screenshots that the game saves, as `Documents\Trove\2026-08-18 222744.png`.

use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;

use iced::widget::image::Handle;
use iced::widget::{Row, column, container, image, row, scrollable};
use iced::widget::{button, center};
use iced::{Alignment, ContentFit, Length, Task};

use crate::app::{self, Launcher, work};
use crate::keys::reach;
use crate::look::{self, words};
use crate::view::{Part, link};
use crate::{files, pc};

/// How many are shown at first, and with each "Show more".
const PAGE: usize = 24;
const WIDTH: u32 = 292;
const HEIGHT: u32 = 164;

#[derive(Clone)]
pub struct Shot {
    path: PathBuf,
    /// When it was taken, as its name says.
    taken: String,
    small: Small,
}

#[derive(Clone)]
enum Small {
    Waits,
    Here(Handle),
    Broken,
}

#[derive(Default)]
pub struct Shots {
    pub open: bool,
    folder: Option<PathBuf>,
    all: Vec<Shot>,
    shown: usize,
    said: Option<String>,
    pub trouble: Option<String>,
}

#[derive(Clone)]
pub enum Message {
    Listed(Result<Vec<Shot>, String>),
    More,
    Small(Vec<(PathBuf, Option<Handle>)>),
    Open(PathBuf),
    Folder(PathBuf),
    Copy(PathBuf),
    Copied(Result<(), String>),
    Delete(PathBuf),
    Deleted(PathBuf, Result<(), String>),
}

fn send(message: Message) -> app::Message {
    app::Message::Shots(message)
}

/// Where the game saves them: the user's documents, wherever Windows has them.
fn folder() -> Option<PathBuf> {
    Some(dirs::document_dir()?.join("Trove"))
}

/// The day and time in the name of a screenshot; none for any other file.
fn taken(name: &str) -> Option<String> {
    let stem = name.strip_suffix(".png")?;
    let fits = stem.len() == 17
        && stem.bytes().zip(b"0000-00-00 000000").all(|(byte, like)| match like {
            b'0' => byte.is_ascii_digit(),
            _ => byte == *like,
        });
    fits.then(|| format!("{} {}:{}", &stem[..10], &stem[11..13], &stem[13..15]))
}

/// The screenshots in `folder`, the last one first.
fn list(folder: &Path) -> Result<Vec<Shot>, String> {
    let inside = match fs::read_dir(folder) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        inside => inside
            .map_err(|error| t!("shots.could_not_be_read", folder = folder.display(), error))?,
    };
    let shots = inside.flatten().filter_map(|entry| {
        let taken = taken(entry.file_name().to_str()?)?;
        entry.file_type().ok()?.is_file().then(|| Shot {
            path: entry.path(),
            taken,
            small: Small::Waits,
        })
    });
    let mut shots: Vec<Shot> = shots.collect();
    shots.sort_by(|a, b| b.path.cmp(&a.path));
    Ok(shots)
}

/// Small pictures of `paths`; none for one that cannot be read.
fn small(paths: &[PathBuf]) -> Vec<(PathBuf, Option<Handle>)> {
    let done = Mutex::new(Vec::new());
    let made = files::each(paths, |path| {
        let picture = ::image::open(path).ok().map(|picture| {
            let small = picture.thumbnail(2 * WIDTH, 2 * HEIGHT).into_rgba8();
            Handle::from_rgba(small.width(), small.height(), small.into_raw())
        });
        files::lock(&done).push((path.clone(), picture));
        Ok(())
    });
    debug_assert!(made.is_ok(), "the work never fails");
    done.into_inner().unwrap_or_default()
}

/// Makes `$data`: the picture itself, and its file for programs that take files.
const DATA: &str = "$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
$data = New-Object System.Windows.Forms.DataObject
$data.SetImage([Drawing.Image]::FromFile($env:TRV_PICTURE))
$files = New-Object System.Collections.Specialized.StringCollection
[void]$files.Add($env:TRV_PICTURE)
$data.SetFileDropList($files)
";
const COPY: &str = "[Windows.Forms.Clipboard]::SetDataObject($data, $true, 10, 100)";

/// Windows asks first where there is no recycle bin.
const RECYCLE: &str = "$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName Microsoft.VisualBasic
[Microsoft.VisualBasic.FileIO.FileSystem]::DeleteFile($env:TRV_PICTURE, 'AllDialogs', 'SendToRecycleBin', 'DoNothing')";

fn with(path: &Path, script: &str) -> Result<String, String> {
    pc::powershell(script, &[("TRV_PICTURE", path.as_os_str())])
}

/// Hands `arguments` to Windows' Explorer.
fn explorer(arguments: &[&OsStr]) -> Result<(), String> {
    let started = Command::new("explorer.exe").args(arguments).spawn();
    started.map(drop).map_err(|error| t!("shots.explorer_did_not_start", error))
}

impl Shots {
    pub fn show(&mut self) -> Task<app::Message> {
        self.open = true;
        self.said = None;
        self.trouble = None;
        if self.folder.is_none() {
            self.folder = folder();
        }
        let Some(folder) = self.folder.clone() else {
            self.trouble = Some(t!("shots.windows_does_not_say_where_your").into());
            return Task::none();
        };
        work(move || send(Message::Listed(list(&folder))))
    }

    /// Asks for the small pictures that are shown next.
    fn more(&mut self) -> Task<app::Message> {
        self.shown = (self.shown + PAGE).min(self.all.len());
        let waits = self.all[..self.shown].iter().filter(|shot| matches!(shot.small, Small::Waits));
        let paths: Vec<PathBuf> = waits.map(|shot| shot.path.clone()).collect();
        if paths.is_empty() {
            return Task::none();
        }
        work(move || send(Message::Small(small(&paths))))
    }

    pub fn update(&mut self, message: Message) -> Task<app::Message> {
        if !matches!(message, Message::Small(_) | Message::Listed(_)) {
            self.said = None;
            self.trouble = None;
        }
        match message {
            Message::Listed(Err(why)) => self.trouble = Some(why),
            Message::Listed(Ok(mut all)) => {
                for shot in &mut all {
                    if let Some(old) = self.all.iter().find(|old| old.path == shot.path) {
                        shot.small = old.small.clone();
                    }
                }
                self.all = all;
                self.shown = 0;
                return self.more();
            }
            Message::More => return self.more(),
            Message::Small(made) => {
                for (path, small) in made {
                    if let Some(shot) = self.all.iter_mut().find(|shot| shot.path == path) {
                        shot.small = small.map_or(Small::Broken, Small::Here);
                    }
                }
            }
            Message::Open(path) => self.trouble = explorer(&[path.as_os_str()]).err(),
            Message::Folder(path) => {
                self.trouble = explorer(&[OsStr::new("/select,"), path.as_os_str()]).err();
            }
            Message::Copy(path) => {
                let copy = move || with(&path, &format!("{DATA}{COPY}")).map(drop);
                return work(move || send(Message::Copied(copy())));
            }
            Message::Copied(Ok(())) => {
                self.said = Some(t!("shots.the_screenshot_is_copied").into())
            }
            Message::Copied(Err(why)) => {
                self.trouble = Some(t!("shots.the_screenshot_could_not_be_copied", why));
            }
            Message::Delete(path) => {
                return work(move || {
                    let done = with(&path, RECYCLE).map(drop);
                    send(Message::Deleted(path, done))
                });
            }
            Message::Deleted(path, Err(why)) => {
                self.trouble = Some(t!("shots.could_not_be_deleted", path = path.display(), why));
            }
            // It is still there when the player says no to Windows.
            Message::Deleted(path, Ok(())) if path.exists() => {}
            Message::Deleted(path, Ok(())) => {
                self.all.retain(|shot| shot.path != path);
                self.said = Some(t!("shots.the_screenshot_is_deleted").into());
                self.shown = self.shown.saturating_sub(PAGE);
                return self.more();
            }
        }
        Task::none()
    }
}

pub fn view(app: &Launcher) -> Part<'_> {
    let shots = &app.shots;
    let trouble = shots.trouble.as_ref().map(|why| words(why.as_str(), 14.0, look::BAD));
    let said = shots.said.as_ref().map(|said| words(said.as_str(), 14.0, look::INK));
    let body: Part = if shots.all.is_empty() {
        let none = t!("shots.the_screenshots_that_you_take_in");
        center(words(none, 16.0, look::INK_2)).into()
    } else {
        let cards = Row::with_children(shots.all.iter().take(shots.shown).map(card));
        let more = shots.shown < shots.all.len();
        let more = more.then(|| link(t!("shots.show_more"), send(Message::More)));
        // Room for the ring around the outer ones.
        let room = iced::Padding::from(5).right(16);
        let all = column![cards.spacing(14).wrap().vertical_spacing(14)].push(more).spacing(10);
        let all = scrollable(all.padding(room)).style(look::scroll);
        all.width(Length::Fill).height(Length::Fill).into()
    };
    column![].push(trouble).push(said).push(body).spacing(12).padding([16, 23]).into()
}

fn card(shot: &Shot) -> Part<'_> {
    let (width, height) = (WIDTH as f32, HEIGHT as f32);
    let small: Part = match &shot.small {
        Small::Here(small) => {
            image(small.clone()).content_fit(ContentFit::Contain).width(width).height(height).into()
        }
        Small::Waits => center(words(t!("shots.loading"), 14.0, look::INK_2)).into(),
        Small::Broken => {
            center(words(t!("shots.this_file_cannot_be_read"), 14.0, look::INK_2)).into()
        }
    };
    let open = button(small)
        .padding(0)
        .width(width)
        .height(height)
        .style(look::plain_button)
        .on_press(send(Message::Open(shot.path.clone())));
    let act =
        |label, message: fn(PathBuf) -> Message| link(label, send(message(shot.path.clone())));
    let acts = row![
        act(t!("shots.copy"), Message::Copy),
        act(t!("shots.show_in_folder"), Message::Folder),
        act(t!("shots.delete"), Message::Delete),
    ];
    let under = column![
        words(shot.taken.as_str(), 14.0, look::INK),
        acts.spacing(18).align_y(Alignment::Center),
    ];
    container(column![reach(open, true), container(under).padding([6, 12])])
        .style(look::card)
        .into()
}

#[cfg(test)]
impl Shots {
    /// Does at once what the window does in the background.
    pub fn load(&mut self) {
        let _ = self.update(Message::Listed(list(self.folder.as_ref().unwrap())));
        let paths: Vec<PathBuf> = self.all.iter().map(|shot| shot.path.clone()).collect();
        let _ = self.update(Message::Small(small(&paths)));
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// Puts pictures in `folder`, with two files that are none of the game's.
    pub fn fill(folder: &Path, many: u32) {
        for n in 0..many {
            let picture = ::image::RgbImage::from_fn(320, 180, |x, y| {
                ::image::Rgb([(x / 2 + n * 40) as u8, (y + n * 25) as u8, 120])
            });
            picture.save(folder.join(format!("2026-08-{:02} 222744.png", n + 1))).unwrap();
        }
        fs::write(folder.join("2026-08-30 111111.png"), "not a picture").unwrap();
        fs::write(folder.join("holiday.png"), "x").unwrap();
        fs::write(folder.join("2026-08-30 111111.jpg"), "x").unwrap();
    }

    pub fn at(folder: &Path) -> Shots {
        Shots { folder: Some(folder.to_owned()), ..Shots::default() }
    }

    #[test]
    fn only_the_games_pictures_are_listed() {
        assert_eq!(taken("2026-08-18 222744.png").as_deref(), Some("2026-08-18 22:27"));
        for other in
            ["2026-08-18 2227.png", "2026-08-18_222744.png", "é026-08-18 22274.png", "a.png"]
        {
            assert_eq!(taken(other), None, "{other}");
        }
        let folder = tempfile::tempdir().unwrap();
        assert!(list(&folder.path().join("none")).unwrap().is_empty());
        fill(folder.path(), 3);
        let days: Vec<String> =
            list(folder.path()).unwrap().iter().map(|shot| shot.taken[8..10].to_owned()).collect();
        assert_eq!(days, ["30", "03", "02", "01"]);
    }

    #[test]
    fn a_page_at_a_time_is_loaded() {
        let folder = tempfile::tempdir().unwrap();
        fill(folder.path(), 28);
        let mut shots = at(folder.path());
        let _ = shots.update(Message::Listed(list(folder.path())));
        assert_eq!(shots.shown, PAGE);
        let first: Vec<PathBuf> = shots.all[..2].iter().map(|shot| shot.path.clone()).collect();
        let _ = shots.update(Message::Small(small(&first)));
        assert!(matches!(shots.all[0].small, Small::Broken));
        assert!(matches!(shots.all[1].small, Small::Here(_)));
        let _ = shots.update(Message::More);
        assert_eq!(shots.shown, 29);
        // Declined: it is still there, and so it stays in the list.
        let _ = shots.update(Message::Deleted(first[1].clone(), Ok(())));
        assert_eq!(shots.all.len(), 29);
        fs::remove_file(&first[1]).unwrap();
        let _ = shots.update(Message::Deleted(first[1].clone(), Ok(())));
        assert_eq!((shots.all.len(), shots.shown), (28, 28));
    }

    #[test]
    fn a_copy_holds_the_picture_and_its_file() {
        let folder = tempfile::tempdir().unwrap();
        fill(folder.path(), 1);
        let ask = format!("{DATA}\"$($data.GetImage().Width) $($data.GetFileDropList().Count)\"");
        let said = with(&folder.path().join("2026-08-01 222744.png"), &ask).unwrap();
        assert_eq!(said.trim(), "320 1");
        assert!(with(&folder.path().join("none.png"), &ask).is_err());
    }

    #[test]
    #[ignore = "leaves a file in the recycle bin"]
    fn a_deleted_one_is_in_the_recycle_bin() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("libretrv launcher test.png");
        fs::write(&path, "a test of the launcher").unwrap();
        with(&path, RECYCLE).unwrap();
        assert!(!path.exists());
    }
}
