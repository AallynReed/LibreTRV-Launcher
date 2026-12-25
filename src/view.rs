//! The window: the banner, the server's notice, and under them the sign-in and the main button.

use std::sync::atomic::Ordering;

use iced::widget::{
    Column, button, center, checkbox, column, container, image, mouse_area, opaque, progress_bar,
    row, scrollable, space, stack, text_input, tooltip,
};
use iced::{Alignment, Color, ContentFit, Element, Length, mouse};

use crate::app::{Files, Launcher, Message, Move, Place};
use crate::files;
use crate::keys::{self, reach};
use crate::look::{self, strong, words};
use crate::mods_view;
use crate::scene::scene;
use crate::seasons::{self, Pick};
use crate::settings::{Shade, TextSize};
use crate::{VERSION, account_view, shots};

pub type Part<'a> = Element<'a, Message>;

/// The height of the part under the banner.
const BELOW: f32 = 276.0;

pub fn view(app: &Launcher) -> Part<'_> {
    if app.shots.open {
        let page = column![mods_view::tabs(app), shots::view(app)];
        return container(page).width(Length::Fill).height(Length::Fill).into();
    }
    if app.account.open {
        let page = container(account_view::view(app)).height(Length::Fill).width(Length::Fill);
        return column![mods_view::tabs(app), page].into();
    }
    if app.mods_open {
        let mods = container(mods_view::view(app)).height(Length::Fill).width(Length::Fill);
        return column![mods_view::tabs(app), mods].into();
    }
    let below = if app.server.is_none() {
        address(app)
    } else {
        let sides = row![
            container(sign_in(app)).width(Length::Fill),
            container(game(app)).width(Length::Fixed(360.0)),
        ];
        sides.spacing(40).into()
    };
    let notice = app.info.as_ref().and_then(|info| info.notice.as_deref());
    let strip = || {
        let words = words(notice?, 14.0, look::INK);
        let strip = container(words).padding([10, 28]).width(Length::Fill);
        Some(strip.style(look::filled(look::LIT)))
    };
    let below = container(below).padding([22, 28]).width(Length::Fill).height(BELOW);
    let below = below.style(look::filled(look::GROUND));
    // The software renderer draws a covering picture past its place, so the rest lies over it.
    let under = column![space().height(mods_view::high(app)), banner(app)]
        .push(strip())
        .push(space().height(BELOW));
    let over = column![mods_view::tabs(app), space::vertical()].push(strip()).push(below);
    let page = stack![under, over];
    if app.settings_open { stack![page, settings(app)].into() } else { page.into() }
}

fn banner(app: &Launcher) -> Part<'_> {
    let board: Part = match app.banners.front() {
        Some(picture) => {
            let picture = image(picture.clone())
                .content_fit(ContentFit::Cover)
                .width(Length::Fill)
                .height(Length::Fill);
            let scene = app.season.map(|season| scene(season, false, app.light, app.moves()));
            stack![picture].push(scene).into()
        }
        None => {
            let name = app.info.as_ref().map_or("LibreTRV", |info| &info.name);
            let scene = app.season.map(|season| scene(season, true, app.light, app.moves()));
            let board = container(space()).width(Length::Fill).height(Length::Fill);
            stack![board.style(look::filled(look::BOARD))]
                .push(scene)
                .push(center(strong(name, 44.0)))
                .into()
        }
    };
    match app.info.as_ref().and_then(|info| info.banner_link.clone()) {
        Some(link) => keys::reach_whole(
            mouse_area(board)
                .on_press(Message::Open(link))
                .interaction(mouse::Interaction::Pointer),
        ),
        None => board,
    }
}

fn trouble(app: &Launcher, place: Place) -> Option<Part<'_>> {
    let (at, why) = app.trouble.as_ref()?;
    (*at == place).then(|| words(why.as_str(), 14.0, look::BAD).into())
}

pub fn plain<'a>(
    label: impl iced::widget::text::IntoFragment<'a>,
    press: Option<Message>,
) -> Part<'a> {
    let on = press.is_some();
    let button = button(iced::widget::text(label).size(15))
        .padding([8, 16])
        .style(look::plain_button)
        .on_press_maybe(press);
    reach(button, on)
}

/// [`plain`] that the keyboard stays on while it cannot be pressed for a moment.
pub fn steady<'a>(label: &'a str, press: Option<Message>) -> Part<'a> {
    let button = button(iced::widget::text(label).size(15))
        .padding([8, 16])
        .style(look::plain_button)
        .on_press_maybe(press);
    reach(button, true)
}

/// [`plain`] that the keyboard is sent to by its `id`.
pub fn plain_as(id: String, label: &str, press: Option<Message>) -> Part<'_> {
    let on = press.is_some();
    let button = button(iced::widget::text(label).size(15))
        .padding([8, 16])
        .style(look::plain_button)
        .on_press_maybe(press);
    keys::reach_as(id.into(), button, on)
}

pub const EYE: &str = "\u{e7b3}";
pub const EYE_SHUT: &str = "\u{ed1a}";

/// The eye that shows a login name, or hides it again. Tab passes it by unless `tab`.
pub fn eye<'a>(shut: bool, press: Message, tab: bool) -> Part<'a> {
    let (icon, does) =
        if shut { (EYE, "Show the login name") } else { (EYE_SHUT, "Hide the login name") };
    let icon = iced::widget::text(icon).size(16).font(iced::Font::with_name("Segoe MDL2 Assets"));
    let eye = button(icon).padding([8, 6]).style(look::link).on_press(press);
    hint(reach(eye, tab), does)
}

/// `part`, which says what it `does` under the mouse.
pub fn hint<'a>(part: Part<'a>, does: impl iced::widget::text::IntoFragment<'a>) -> Part<'a> {
    let hint = container(words(does, 13.0, look::INK)).padding([4, 8]).style(look::dialog);
    tooltip(part, hint, tooltip::Position::Top).into()
}

pub fn tab<'a>(
    label: impl iced::widget::text::IntoFragment<'a>,
    shown: bool,
    press: impl Into<Option<Message>>,
) -> Part<'a> {
    let button = button(iced::widget::text(label).size(15))
        .padding([7, 16])
        .style(look::tab(shown))
        .on_press_maybe(press.into());
    reach(button, true)
}

pub fn link(label: &str, press: Message) -> Part<'_> {
    let button = button(iced::widget::text(label).size(15))
        .padding([8, 0])
        .style(look::link)
        .on_press(press);
    reach(button, true)
}

fn address(app: &Launcher) -> Part<'_> {
    let field = text_input("login.example.org", &app.typed_server)
        .id("server")
        .on_input(Message::ServerTyped)
        .on_submit(Message::Connect)
        .padding([9, 12])
        .size(15)
        .style(look::field)
        .width(Length::Fixed(360.0));
    column![
        strong("Which server?", 20.0),
        words("Type the address that the server's admin gave you.", 15.0, look::INK_2),
        row![field, plain("Connect", Some(Message::Connect))].spacing(10),
    ]
    .push(trouble(app, Place::Server))
    .push(app.adding_server.then(|| link("Back", Message::AddServer(false))))
    .spacing(10)
    .into()
}

/// The accounts, each with its own Play.
fn accounts(app: &Launcher) -> Part<'_> {
    let free = !app.signing_in && !app.account.is_ending();
    let ready = matches!(app.files, Files::Ready) && app.info.is_some() && free;
    let names = app.accounts();
    let several = names.len() > 1;
    let rows = names.into_iter().map(|name| {
        let plays = app.plays(name);
        let label = match () {
            () if plays => "Playing",
            () if app.resuming.as_deref() == Some(name) && app.checking_mods => "Checking",
            () if app.resuming.as_deref() == Some(name) => "Signing in",
            () => "Play",
        };
        let play = (ready && !plays).then(|| Message::Play(name.to_owned()));
        let revealed = app.revealed.contains(name);
        let login = revealed.then(|| words(name, 14.0, look::INK_2));
        let names = row![strong(app.label(name), 16.0)]
            .push(login)
            .push(eye(!revealed, Message::Reveal(name.to_owned()), true))
            .spacing(10)
            .align_y(Alignment::Center);
        let pick = several.then(|| {
            let press = |on| Message::Together(name.to_owned(), on);
            let tick = checkbox(app.is_together(name)).on_toggle(press).style(look::check);
            hint(reach(tick, true), "Start this one with the others that are ticked")
        });
        let whole = row![]
            .push(pick)
            .push(container(names).width(Length::Fill).clip(true))
            .push(link("Sign out", Message::SignOut(name.to_owned())))
            .push(container(plain(label, play)).align_right(Length::Fixed(104.0)));
        container(whole.spacing(12).align_y(Alignment::Center))
            .padding([4, 14])
            .style(look::card)
            .into()
    });
    let rows = Column::with_children(rows).spacing(6).padding(iced::Padding::ZERO.right(14));
    let list = scrollable(rows).style(look::scroll).height(Length::Fill);
    let together = app.together().len();
    let together = (several && together > 1).then(|| {
        let press = ready.then_some(Message::PlayTogether);
        plain(format!("Play {together} together"), press)
    });
    let arrange = app.games.len() > 1;
    let arrange = arrange.then(|| link("Arrange the windows", Message::Arrange));
    let foot = row![link("Add an account", Message::AddAccount)].push(arrange).push(together);
    column![list]
        .push(trouble(app, Place::SignIn))
        .push(foot.spacing(18).align_y(Alignment::Center))
        .spacing(6)
        .into()
}

fn sign_in(app: &Launcher) -> Part<'_> {
    if !app.asks_name() {
        return accounts(app);
    }
    let ready = app.info.is_some() && !app.signing_in;
    let field = |id: &'static str, value: &str, typed: fn(String) -> Message| {
        text_input("", value)
            .id(id)
            .on_input_maybe(ready.then_some(typed))
            .on_submit(Message::SignIn)
            .secure(id == "password" || (id == "name" && app.name_hidden))
            .padding([8, 12])
            .size(15)
            .style(look::field)
            .width(Length::Fixed(320.0))
    };
    let label = if app.signing_in { "Signing in" } else { "Sign in" };
    let press = (ready && app.typed_both()).then_some(Message::SignIn);
    let keep = checkbox(app.settings.keep)
        .label("Keep me signed in")
        .on_toggle(Message::Keep)
        .size(18)
        .text_size(14)
        .style(look::check);
    let mut buttons = row![plain(label, press)].spacing(18).align_y(Alignment::Center);
    if !app.accounts().is_empty() || app.asks_code.is_some() {
        buttons = buttons.push(link("Back", Message::ShowAccounts));
    }
    if app.asks_code == Some(true) {
        buttons = buttons.push(link("Send another code", Message::MailAgain));
    }
    let sign_up = app.info.as_ref().and_then(|info| info.sign_up.clone());
    if let Some(page) = sign_up.filter(|_| app.asks_code.is_none()) {
        buttons = buttons.push(link("Create an account", Message::Open(page)));
    }
    if app.asks_code.is_some() {
        let code = field("code", &app.code, Message::CodeTyped);
        return column![
            strong("One more step", 16.0),
            words(app.code_ask.as_str(), 14.0, look::INK_2),
            column![words("Code, or a recovery code", 13.0, look::INK_2), code].spacing(3),
        ]
        .push(trouble(app, Place::SignIn))
        .push(buttons)
        .spacing(10)
        .into();
    }
    let name = field("name", &app.name, Message::NameTyped);
    let shown = (!app.name.is_empty()).then(|| eye(app.name_hidden, Message::RevealTyped, false));
    let name = row![name].push(shown).spacing(6).align_y(Alignment::Center);
    let password = field("password", &app.password, Message::PasswordTyped);
    let form: Column<Message> = column![
        column![words("Login name (not your In-Game Name)", 13.0, look::INK_2), name].spacing(3),
        column![words("Password", 13.0, look::INK_2), password].spacing(3),
    ];
    match trouble(app, Place::SignIn) {
        Some(why) => form.push(why).push(buttons),
        None => form.push(reach(keep, true)).push(buttons),
    }
    .spacing(10)
    .into()
}

/// The main button's words, whether it can be pressed, and the line under it.
fn state(app: &Launcher) -> (&'static str, bool, String) {
    if app.asking {
        return ("Play", false, "Asking the server.".into());
    }
    if app.updating {
        return ("Play", false, "Getting the launcher up to date.".into());
    }
    if app.info.is_none() {
        return ("Try again", true, String::new());
    }
    match &app.files {
        Files::Unknown => ("Check again", true, String::new()),
        Files::Checking => ("Stop", true, "Checking the game's files.".into()),
        Files::Lacking(_, lacks) => {
            let size = look::size(lacks.bytes);
            if lacks.all {
                return ("Install", true, format!("{size} to download."));
            }
            let files = if lacks.files == 1 { "file" } else { "files" };
            if !app.games.is_empty() {
                let words =
                    "A new version of the game is out. Update it once you have closed the game.";
                return ("Update", true, words.into());
            }
            ("Update", true, format!("{} {files} to download, {size}.", lacks.files))
        }
        Files::Moving => {
            let total = app.progress.total.load(Ordering::Relaxed);
            let done = look::size(app.progress.done.load(Ordering::Relaxed));
            let so_far = format!(" {done} of {}.", look::size(total));
            let so_far = if total > 0 { so_far } else { String::new() };
            ("Stop", true, format!("Moving the game.{so_far}"))
        }
        Files::Fetching => {
            let done = look::size(app.progress.done.load(Ordering::Relaxed));
            let total = look::size(app.progress.total.load(Ordering::Relaxed));
            let rest = app.speed().map_or_else(String::new, |(speed, left)| {
                format!(" {} a second, {} left.", look::size(speed), time(left))
            });
            ("Stop", true, format!("{done} of {total}.{rest}"))
        }
        Files::Ready if app.checking_mods => ("Play", false, "Checking your mods.".into()),
        Files::Ready if app.signing_in => ("Play", false, "Signing in.".into()),
        Files::Ready if app.asks_name() => ("Play", app.typed_both(), "Sign in to play.".into()),
        Files::Ready => match app.chosen() {
            Some(name) if app.plays(name) => {
                ("Playing", false, format!("{} is in the game.", app.label(name)))
            }
            Some(name) => ("Play", true, format!("Ready, as {}.", app.label(name))),
            None => ("Play", false, String::new()),
        },
    }
}

/// `seconds` as a player reads them.
fn time(seconds: u64) -> String {
    match seconds {
        0..60 => format!("{seconds} s"),
        60..3600 => format!("{} min", seconds.div_ceil(60)),
        _ => format!("{} h {} min", seconds / 3600, seconds % 3600 / 60),
    }
}

/// What to try after a crash.
fn help<'a>(app: &Launcher) -> Option<Part<'a>> {
    let name = app.crashed.clone()?;
    let free = app.games.is_empty() && matches!(app.files, Files::Ready);
    let check = free.then(|| link("Check the files", Message::CheckAll));
    let bare = (!app.plays(&name)).then(|| link("Start without mods", Message::PlayBare(name)));
    Some(row![].push(check).push(bare).spacing(18).into())
}

fn game(app: &Launcher) -> Part<'_> {
    let (label, enabled, under) = state(app);
    let main = button(center(strong(label, 21.0)))
        .width(Length::Fill)
        .height(Length::Fixed(60.0))
        .padding(0)
        .style(look::main_button)
        .on_press_maybe(enabled.then_some(Message::Main));
    let mut side = column![reach(main, enabled)].spacing(10).height(Length::Fill);
    if app.busy() {
        let done = app.progress.done.load(Ordering::Relaxed) as f32;
        let total = app.progress.total.load(Ordering::Relaxed).max(1) as f32;
        side = side.push(progress_bar(0.0..=total, done).girth(8).style(look::bar));
    }
    if !under.is_empty() {
        side = side.push(words(under, 15.0, look::INK_2));
    }
    if matches!(app.files, Files::Fetching) {
        let file = files::lock(&app.progress.file).clone();
        let name = file.rsplit('/').next().unwrap_or_default();
        side = side.push(words(look::short(name, 44), 13.0, look::INK_2));
    }
    let foot = row![space::horizontal(), link("Settings", Message::OpenSettings)];
    side.push(trouble(app, Place::Files))
        .push(help(app))
        .push(trouble(app, Place::Server))
        .push(space::vertical())
        .push(foot)
        .into()
}

/// Whether the game goes along to the folder just chosen.
fn move_question(asked: &Move) -> Part<'_> {
    let to = words(format!("Chosen: {}", asked.to.display()), 15.0, look::INK);
    let (said, buttons) = match &asked.why {
        None => (
            "Move the installed game there, or leave it and install the game again there?",
            row![
                plain("Move the game", Some(Message::MoveTo(true))),
                plain("Install again", Some(Message::MoveTo(false))),
            ],
        ),
        Some(why) => {
            (why.as_str(), row![plain("Use it without moving", Some(Message::MoveTo(false)))])
        }
    };
    let buttons = buttons.push(link("Cancel", Message::MoveEnd)).spacing(12);
    column![to, words(said, 14.0, look::INK_2), buttons.align_y(Alignment::Center)]
        .spacing(8)
        .into()
}

/// One of a few, picked with tabs.
fn choice<'a, T: Copy + PartialEq>(
    said: &'a str,
    now: T,
    all: &[(&'a str, T)],
    pick: fn(T) -> Message,
) -> Part<'a> {
    let all = all.iter().map(|&(label, one)| tab(label, now == one, pick(one)));
    column![words(said, 13.0, look::INK_2), row(all).spacing(6).wrap()].spacing(4).into()
}

fn settings(app: &Launcher) -> Part<'_> {
    let free = !app.busy() && app.games.is_empty();
    let choose = plain("Choose another folder", free.then_some(Message::ChooseFolder));
    let check = free && app.info.is_some();
    let check = plain("Check every file", check.then_some(Message::CheckAll));
    let caption = |text| words(text, 13.0, look::INK_2);
    let folder: Part = match &app.moving {
        Some(asked) => move_question(asked),
        None => row![choose, check].spacing(10).into(),
    };
    let shades = [("As Windows", Shade::Windows), ("Dark", Shade::Dark), ("Light", Shade::Light)];
    let sizes =
        [("Normal", TextSize::Normal), ("Large", TextSize::Large), ("Larger", TextSize::Larger)];
    let mut parts = column![
        column![caption("Game folder"), words(app.folder().display().to_string(), 15.0, look::INK)],
        folder,
    ]
    .push(trouble(app, Place::Files))
    .push(choice("Colours", app.settings.shade, &shades, Message::Shade))
    .push(choice("Text size", app.settings.text, &sizes, Message::Text));
    let mut themes = vec![("Automatic", Pick::Automatic), ("None", Pick::Never)];
    themes.extend(seasons::ALL.iter().map(|season| (season.label, Pick::One(season))));
    parts = parts.push(choice("Theme", app.settings.theme, &themes, Message::Theme));
    let discord = app.info.as_ref().filter(|info| info.discord_app.is_some()).map(|info| {
        let tick = checkbox(app.settings.discord)
            .label(format!("Show \"Playing on {}\" on Discord", look::short(&info.name, 40)))
            .on_toggle(Message::Discord)
            .size(18)
            .text_size(15)
            .style(look::check);
        reach(tick, true)
    });
    parts = parts.push(discord);
    if let Some(server) = &app.server {
        parts = parts.push(column![caption("Server"), words(server.as_str(), 15.0, look::INK)]);
        let switch = app.may_switch();
        let added = !app.settings.added.is_empty();
        let add = plain("Add a server", switch.then_some(Message::AddServer(true)));
        let leave = app.may_leave().then(|| {
            let label = if added { "Remove this server" } else { "Use another server" };
            let press = (free && switch).then_some(Message::LeaveServer);
            plain_as("leave".into(), label, press)
        });
        parts = parts.push(row![add].push(leave).spacing(10));
        let told = "Removing a server signs out its accounts and leaves its game in its folder.";
        parts = parts.push((added && app.may_leave()).then(|| caption(told)));
    }
    let said = if app.copied {
        "The details are copied. Paste them where you ask for help."
    } else {
        "Version, folder and last errors, without your login names, for a help request."
    };
    let foot = row![
        plain("Copy details", Some(Message::CopyDetails)),
        caption(said).width(Length::Fill),
        plain("Close", Some(Message::CloseSettings)),
    ];
    // Room for the ring around the first and the last of them.
    let parts = parts.spacing(14).padding(iced::Padding::from([5, 5]).right(18));
    let card = column![
        row![
            strong("Settings", 20.0),
            space::horizontal(),
            words(format!("Version {VERSION}"), 13.0, look::INK_2),
        ]
        .align_y(Alignment::Center),
        scrollable(parts).style(look::scroll).width(Length::Fill).height(Length::Fill),
        foot.spacing(14).align_y(Alignment::Center),
    ];
    let card = container(card.spacing(12))
        .id(keys::OVER)
        .padding(24)
        .width(Length::Fixed(620.0))
        .height(Length::Fill)
        .max_height(600)
        .style(look::dialog);
    let dim = |_: &iced::Theme| look::painted(Color { a: 0.65, ..Color::BLACK });
    let behind = center(opaque(card)).padding(24).style(dim);
    opaque(mouse_area(behind).on_press(Message::CloseSettings))
}
