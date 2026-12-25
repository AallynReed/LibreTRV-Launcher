//! The Mods tab as the window draws it.

use iced::widget::{
    Column, button, center, column, container, image, row, scrollable, space, text_input,
};
use iced::{Alignment, ContentFit, Length};

use crate::app::{Launcher, Message};
use crate::keys::reach;
use crate::look::{self, strong, words};
use crate::mods::{Found, Message as Do, Mine, Mods, Page};
use crate::play;
use crate::view::{Part, link, plain, tab};
use crate::{account_view, assign};

pub fn view(app: &Launcher) -> Part<'_> {
    let mods = &app.mods;
    if !app.folder().join(play::EXE).is_file() {
        return center(words("Install the game first, then add mods here.", 16.0, look::INK_2))
            .into();
    }
    if let Some(asked) = &app.assign {
        return assign::view(app, asked);
    }
    if app.shares_mods() {
        let trouble = mods.trouble.as_ref().map(|why| words(why.as_str(), 14.0, look::BAD));
        return column![].push(whose(app)).push(trouble).push(shared(app)).padding([16, 28]).into();
    }
    let body: Part = match mods.page {
        Page::Mine => mine(mods, !app.accounts().is_empty()),
        _ => found(mods),
    };
    column![]
        .push(whose(app))
        .push(head(mods))
        .push(
            (!app.games.is_empty()).then(|| {
                words("Changes show up the next time the game starts.", 14.0, look::INK_2)
            }),
        )
        .push(mods.trouble.as_ref().map(|why| words(why.as_str(), 14.0, look::BAD)))
        .push(mods.said.as_ref().map(|said| words(said.as_str(), 14.0, look::INK)))
        .push(mods.removed.as_ref().map(|(name, _)| {
            let said = words(format!("{name} is removed."), 14.0, look::INK);
            row![said, link("Undo", Message::Mods(Do::Undo))].spacing(14).align_y(Alignment::Center)
        }))
        .push(body)
        .spacing(12)
        .padding([16, 28])
        .into()
}

/// Whose mods the tab shows, once there is an account.
fn whose(app: &Launcher) -> Option<Part<'_>> {
    let accounts = app.accounts();
    if accounts.is_empty() {
        return None;
    }
    let of = app.mods_of.as_deref();
    let mut tabs = row![tab("Shared mods", of.is_none(), Message::ModsOf(None))].spacing(6);
    for name in accounts {
        tabs = tabs.push(tab(
            app.label(name),
            of == Some(name),
            Message::ModsOf(Some(name.to_owned())),
        ));
    }
    let bar = scrollable::Scrollbar::new().width(4).scroller_width(4);
    let tabs = scrollable(tabs).direction(scrollable::Direction::Horizontal(bar));
    let back = of
        .filter(|name| app.has_own_mods(name))
        .map(|name| link("Use the shared mods instead", Message::OwnMods(name.to_owned(), false)));
    let whole = row![container(tabs).width(Length::Fill)].push(back).spacing(16);
    Some(whole.align_y(Alignment::Center).into())
}

/// The tab of an account that plays with the shared mods.
fn shared(app: &Launcher) -> Part<'_> {
    let name = app.mods_of.as_deref().unwrap_or_default();
    let give = if app.parting { "Copying the mods" } else { "Give it mods of its own" };
    let press = (!app.parting).then(|| Message::OwnMods(name.to_owned(), true));
    center(
        column![
            strong(format!("{} plays with the shared mods.", app.label(name)), 18.0),
            words("Its own mods start as a copy of the shared ones.", 15.0, look::INK_2),
            plain(give, press),
        ]
        .spacing(12)
        .align_x(Alignment::Center),
    )
    .into()
}

fn head(mods: &Mods) -> Part<'_> {
    let page = |label, page| tab(label, mods.page == page, Message::Mods(Do::Show(page)));
    let pages = row![
        page("Installed", Page::Mine),
        page("Mods hub", Page::Hub),
        page("Modpacks", Page::Packs),
        page("Trovesaurus", Page::Trovesaurus),
    ];
    let right: Option<Part> = match mods.page {
        Page::Mine => {
            let all = mods.doing.is_empty().then_some(Message::Mods(Do::UpdateAll));
            let all = (mods.newer.len() > 1).then(|| plain("Update all", all));
            let add = plain("Add files", Some(Message::PickFiles));
            Some(row![].push(all).push(add).spacing(10).into())
        }
        _ => {
            let field = text_input("Search by name or author", &mods.typed)
                .id("mods")
                .on_input(|typed| Message::Mods(Do::Typed(typed)))
                .on_submit(Message::Mods(Do::Search))
                .padding([8, 12])
                .size(15)
                .style(look::field)
                .width(Length::Fixed(280.0));
            let search = plain("Search", Some(Message::Mods(Do::Search)));
            Some(row![field, search].spacing(10).into())
        }
    };
    row![pages.spacing(6), space::horizontal()]
        .push(right)
        .height(Length::Fixed(40.0))
        .align_y(Alignment::Center)
        .into()
}

fn mine(mods: &Mods, accounts: bool) -> Part<'_> {
    let Some(mine) = &mods.mine else {
        return middle("Reading the mods.");
    };
    if mine.is_empty() {
        return middle(
            "No mods yet. Find some under Mods hub or Trovesaurus, or drop mod files here.",
        );
    }
    list(mine.iter().map(|entry| my_row(mods, entry, accounts)))
}

fn my_row<'a>(mods: &'a Mods, entry: &'a Mine, accounts: bool) -> Part<'a> {
    let busy = mods.doing.contains(&entry.path);
    let act = |what: Do| (!busy).then_some(Message::Mods(what));
    let under = match entry.clashes.as_slice() {
        clashes if entry.on && !clashes.is_empty() => {
            words(format!("Changes the same files as {}.", clashes.join(", ")), 13.0, look::BAD)
        }
        _ => words(format!("by {}", entry.author), 13.0, look::INK_2),
    };
    let mut buttons = row![].spacing(8).align_y(Alignment::Center);
    if mods.newer.contains_key(&entry.path) {
        let label = if busy { "Working" } else { "Update" };
        buttons = buttons.push(plain(label, act(Do::Update(entry.path.clone()))));
    }
    if accounts && !entry.workshop && !busy {
        buttons = buttons.push(link("Accounts", Message::AssignMod(entry.path.clone())));
    }
    let label = if entry.on { "Turn off" } else { "Turn on" };
    buttons = buttons.push(plain(label, act(Do::Toggle(entry.path.clone()))));
    if entry.workshop {
        buttons = buttons.push(words("From Steam", 13.0, look::INK_2));
    } else {
        buttons = buttons.push(plain("Remove", act(Do::Remove(entry.path.clone()))));
    }
    let ink = if entry.on { look::INK } else { look::INK_2 };
    let name = strong(entry.name.as_str(), 16.0).style(look::ink(ink));
    let name = row![name].push((!entry.on).then(|| words("Off", 13.0, look::INK_2))).spacing(10);
    line(entry.picture.as_ref(), column![name, under], buttons.into())
}

fn found(mods: &Mods) -> Part<'_> {
    let Some(listing) = &mods.listing else {
        return middle(if mods.trouble.is_some() { "" } else { "Looking." });
    };
    if listing.mods.is_empty() {
        return middle("Nothing matches that.");
    }
    let turn = |label, page: i64| {
        let there = (1..=listing.pages).contains(&page);
        plain(label, there.then_some(Message::Mods(Do::Turn(page))))
    };
    let at = format!("Page {} of {}", listing.page, listing.pages);
    let foot = row![
        turn("Previous", listing.page - 1),
        words(at, 14.0, look::INK_2),
        turn("Next", listing.page + 1),
    ];
    column![
        list(listing.mods.iter().map(|entry| found_row(mods, entry))),
        container(foot.spacing(16).align_y(Alignment::Center)).center_x(Length::Fill),
    ]
    .spacing(12)
    .into()
}

fn found_row<'a>(mods: &'a Mods, entry: &'a Found) -> Part<'a> {
    let pack = entry.variants > 0;
    let get = if pack { Do::GetPack(entry.id.clone(), None) } else { Do::Get(entry.id.clone()) };
    let get = Some(Message::Mods(get));
    let get = match entry {
        _ if mods.doing.contains(&entry.id) => plain("Installing", None),
        entry if entry.outdated => plain("Update", get),
        entry if entry.installed => plain("Installed", None),
        _ => plain("Install", get),
    };
    let mut buttons = row![].spacing(14).align_y(Alignment::Center);
    if let Some(page) = &entry.link {
        buttons = buttons.push(link("Details", Message::Open(page.clone())));
    }
    let mut by = format!("by {}, {} downloads", entry.author, thousands(entry.downloads));
    if pack {
        by = format!("{} mods, {by}", entry.mods);
    }
    let mut about = column![strong(entry.name.as_str(), 16.0), words(by, 13.0, look::INK_2)];
    if !entry.summary.is_empty() {
        about = about.push(words(look::short(&entry.summary, 100), 13.0, look::INK_2));
    }
    let whole = line(entry.picture.as_ref(), about, buttons.push(get).into());
    let Some((_, variants)) = mods.choosing.as_ref().filter(|(id, _)| *id == entry.id) else {
        return whole;
    };
    let variants = variants.iter().map(|variant| {
        let get = Do::GetPack(entry.id.clone(), Some(variant.name.clone()));
        let label = iced::widget::text(format!("{}, {} mods", variant.label, variant.mods));
        let button = button(label.size(15))
            .padding([8, 16])
            .style(look::plain_button)
            .on_press(Message::Mods(get));
        reach(button, true)
    });
    let choice = row![words("Which one?", 14.0, look::INK)].extend(variants).spacing(10);
    let choice = choice.align_y(Alignment::Center).wrap();
    column![whole, container(choice).padding([4, 14])].spacing(4).into()
}

fn line<'a>(
    picture: Option<&iced::widget::image::Handle>,
    about: Column<'a, Message>,
    buttons: Part<'a>,
) -> Part<'a> {
    let picture: Part = match picture {
        Some(picture) => {
            image(picture.clone()).content_fit(ContentFit::Contain).width(96).height(54).into()
        }
        None => space().width(96).height(54).into(),
    };
    let picture = container(picture).style(look::filled(look::FIELD));
    let line = row![picture, about.spacing(1).width(Length::Fill), buttons];
    container(line.spacing(16).align_y(Alignment::Center))
        .padding([10, 14])
        .width(Length::Fill)
        .style(look::card)
        .into()
}

fn list<'a>(rows: impl Iterator<Item = Part<'a>>) -> Part<'a> {
    let rows = Column::with_children(rows).spacing(8).padding(iced::Padding::ZERO.right(16));
    scrollable(rows).style(look::scroll).width(Length::Fill).height(Length::Fill).into()
}

fn middle(said: &str) -> Part<'_> {
    center(words(said, 16.0, look::INK_2)).into()
}

/// The tabs over the window: the game, its mods, its screenshots and the account.
pub fn tabs(app: &Launcher) -> Part<'_> {
    let count = app.mods.newer.len();
    let mods = tab("Mods", app.mods_open, Message::ShowMods(true));
    let news = (count > 0).then(|| {
        let updates = if count == 1 { "update" } else { "updates" };
        words(format!("{count} {updates}"), 13.0, look::MARK)
    });
    let play = !app.mods_open && !app.shots.open && !app.account.open;
    let shots = tab("Screenshots", app.shots.open, Message::ShowShots);
    let tabs = row![tab("Play", play, Message::ShowMods(false)), mods].push(news).push(shots);
    let tabs = tabs.push(account_view::heading(app));
    let newer = app.newer.as_ref().map(|version| {
        let said = words(format!("Launcher {version} is out."), 14.0, look::INK);
        row![said, link("Update it now", Message::UpdateLauncher)]
            .spacing(12)
            .align_y(Alignment::Center)
    });
    container(tabs.push(space::horizontal()).push(newer).spacing(6).align_y(Alignment::Center))
        .padding([6, 28])
        .width(Length::Fill)
        .height(Length::Fixed(TABS))
        .style(look::filled(look::PANEL))
        .into()
}

/// The height of the tabs.
pub const TABS: f32 = 48.0;

fn thousands(number: i64) -> String {
    let digits = number.max(0).to_string();
    let mut out = String::new();
    for (at, digit) in digits.chars().enumerate() {
        if at > 0 && (digits.len() - at).is_multiple_of(3) {
            out.push(' ');
        }
        out.push(digit);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_read_well() {
        assert_eq!([0, 999, 1000, 1_234_567].map(thousands), ["0", "999", "1 000", "1 234 567"]);
    }
}
