//! The Mods tab as the window draws it.

use iced::widget::{
    Column, button, center, column, container, image, row, scrollable, space, text_input,
};
use iced::{Alignment, ContentFit, Length};

use crate::app::{Launcher, Message};
use crate::keys::reach;
use crate::look::{self, strong, words};
use crate::mods::{Found, Message as Do, Mine, Mods, Page, Sort};
use crate::play;
use crate::view::{Part, hint, link, plain, steady, tab};
use crate::{account_view, assign, home, share};

pub fn view(app: &Launcher) -> Part<'_> {
    let mods = &app.mods;
    if !app.folder().join(play::EXE).is_file() {
        return center(words(t!("mods_view.install_the_game_first_then_add"), 16.0, look::INK_2))
            .into();
    }
    if let Some(asked) = &app.assign {
        return assign::view(app, asked);
    }
    if app.shares_mods() {
        let trouble = mods.trouble.as_ref().map(|why| words(why.as_str(), 14.0, look::BAD));
        return column![].push(whose(app)).push(trouble).push(shared(app)).padding([16, 28]).into();
    }
    if let Some(share) = &mods.share {
        return column![].push(whose(app)).push(share::view(mods, share)).padding([16, 28]).into();
    }
    let body: Part = match mods.page {
        Page::Mine => mine(mods, !app.accounts().is_empty()),
        _ => found(mods),
    };
    column![]
        .push(whose(app))
        .push(head(mods))
        .push(profiles(mods))
        .push(sorting(mods))
        .push(
            (!app.games.is_empty())
                .then(|| words(t!("mods_view.changes_show_up_the_next_time"), 14.0, look::INK_2)),
        )
        .push(mods.trouble.as_ref().map(|why| words(why.as_str(), 14.0, look::BAD)))
        .push(mods.said.as_ref().map(|said| words(said.as_str(), 14.0, look::INK)))
        .push(mods.removed.as_ref().map(|(name, _)| {
            let said = words(t!("mods_view.is_removed", name), 14.0, look::INK);
            row![said, link(t!("mods_view.undo"), Message::Mods(Do::Undo))]
                .spacing(14)
                .align_y(Alignment::Center)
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
    let mut tabs =
        row![tab(t!("mods_view.shared_mods"), of.is_none(), Message::ModsOf(None))].spacing(6);
    for name in accounts {
        tabs = tabs.push(tab(
            app.label(name),
            of == Some(name),
            Message::ModsOf(Some(name.to_owned())),
        ));
    }
    let back = of.filter(|name| app.has_own_mods(name)).map(|name| {
        link(t!("mods_view.use_the_shared_mods_instead"), Message::OwnMods(name.to_owned(), false))
    });
    let whole = row![sideways(tabs)].push(back).spacing(16);
    Some(whole.align_y(Alignment::Center).into())
}

/// `tabs` in one line, which scrolls when the window is too narrow for them.
fn sideways<'a>(tabs: impl Into<Part<'a>>) -> Part<'a> {
    let bar = scrollable::Scrollbar::new().width(4).scroller_width(4);
    let line = scrollable(container(tabs).padding([7, 3]));
    let line = line.direction(scrollable::Direction::Horizontal(bar)).style(look::scroll);
    container(line).width(Length::Fill).into()
}

/// The tab of an account that plays with the shared mods.
fn shared(app: &Launcher) -> Part<'_> {
    let name = app.mods_of.as_deref().unwrap_or_default();
    let give = if app.parting {
        t!("mods_view.copying_the_mods")
    } else {
        t!("mods_view.give_it_mods_of_its_own")
    };
    let press = (!app.parting).then(|| Message::OwnMods(name.to_owned(), true));
    center(
        column![
            strong(t!("mods_view.plays_with_the_shared_mods", name = app.label(name)), 18.0),
            words(t!("mods_view.its_own_mods_start_as_a"), 15.0, look::INK_2),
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
        page(t!("mods_view.installed"), Page::Mine),
        page(t!("mods_view.mods_hub"), Page::Hub),
        page(t!("mods_view.modpacks"), Page::Packs),
        page(t!("mods_view.trovesaurus"), Page::Trovesaurus),
    ];
    let right: Option<Part> = match mods.page {
        Page::Mine => {
            let all = mods.doing.is_empty().then_some(Message::Mods(Do::UpdateAll));
            let all = (mods.newer.len() > 1).then(|| plain(t!("mods_view.update_all"), all));
            let add = plain(t!("mods_view.add_files"), Some(Message::PickFiles));
            let share =
                plain(t!("mods_view.share"), Some(Message::Mods(Do::Share(share::Message::Open))));
            Some(row![].push(all).push(share).push(add).spacing(10).into())
        }
        _ => {
            let field = text_input(t!("mods_view.search_by_name_or_author"), &mods.typed)
                .id("mods")
                .on_input(|typed| Message::Mods(Do::Typed(typed)))
                .on_submit(Message::Mods(Do::Search))
                .padding([8, 12])
                .size(15)
                .style(look::field)
                .font(look::font())
                .width(Length::Fill);
            let field = container(field).width(Length::Fill).max_width(280.0);
            let search = plain(t!("mods_view.search"), Some(Message::Mods(Do::Search)));
            let whole = row![space::horizontal().width(Length::Shrink), field, search];
            Some(container(whole.spacing(10)).align_right(Length::Fill).into())
        }
    };
    let gap = (mods.page == Page::Mine).then(space::horizontal);
    row![pages.spacing(6)]
        .push(gap)
        .push(right)
        .height(Length::Fixed(40.0))
        .align_y(Alignment::Center)
        .into()
}

/// The profiles of the installed mods, and a new one for those that are on now.
fn profiles(mods: &Mods) -> Option<Part<'_>> {
    let any = mods.mine.as_ref().is_some_and(|mine| !mine.is_empty());
    if mods.page != Page::Mine || !(any || !mods.profiles.is_empty()) {
        return None;
    }
    let now = mods.profile().map(|profile| profile.name.as_str());
    let mut line = row![words(t!("mods_view.profile"), 13.0, look::INK_2)]
        .spacing(4)
        .align_y(Alignment::Center);
    for profile in &mods.profiles {
        let name = profile.name.as_str();
        line = line.push(tab(name, now == Some(name), Message::Mods(Do::Profile(name.into()))));
    }
    if mods.profiles.is_empty() {
        line = line.push(words(t!("mods_view.none_yet"), 13.0, look::INK_2));
    }
    let delete =
        now.map(|name| link(t!("mods_view.delete"), Message::Mods(Do::DeleteProfile(name.into()))));
    let field = text_input(t!("mods_view.name_for_these_mods"), &mods.naming)
        .id("profile")
        .on_input(|name| Message::Mods(Do::Naming(name)))
        .on_submit(Message::Mods(Do::SaveProfile))
        .padding([8, 12])
        .size(15)
        .style(look::field)
        .font(look::font())
        .width(Length::Fixed(190.0));
    let named = !mods.naming.trim().is_empty() && mods.doing.is_empty();
    let save = steady(t!("mods_view.save"), named.then_some(Message::Mods(Do::SaveProfile)));
    let save = hint(save, t!("mods_view.keep_which_mods_are_on_now"));
    Some(
        row![sideways(line)]
            .push(
                delete
                    .map(|delete| hint(delete, t!("mods_view.delete_this_profile_the_mods_stay"))),
            )
            .push(field)
            .push(save)
            .spacing(10)
            .align_y(Alignment::Center)
            .into(),
    )
}

/// How the page is sorted, and the categories to pick from.
fn sorting(mods: &Mods) -> Part<'_> {
    let mut line = row![words(t!("mods_view.sort_by"), 13.0, look::INK_2)]
        .spacing(4)
        .align_y(Alignment::Center);
    if mods.page == Page::Mine {
        for (label, sort) in [
            (t!("mods_view.name"), Sort::Name),
            (t!("mods_view.author"), Sort::Author),
            (t!("mods_view.newest"), Sort::Newest),
        ] {
            line = line.push(tab(label, mods.sort == sort, Message::Mods(Do::Sort(sort))));
        }
    }
    for (label, sort) in mods.page.sorts() {
        line = line.push(tab(label, mods.site_sort == sort, Message::Mods(Do::SiteSort(sort))));
    }
    let categories = mods.categories();
    if !categories.is_empty() {
        let pick = |category: Option<String>| Message::Mods(Do::Category(category));
        let none = mods.category.is_none();
        line = line.push(space().width(12)).push(words(t!("mods_view.show"), 13.0, look::INK_2));
        line = line.push(tab(t!("mods_view.all"), none, pick(None)));
        for category in categories {
            let shown =
                mods.category.as_ref().is_some_and(|one| one.eq_ignore_ascii_case(category));
            line = line.push(tab(category.to_owned(), shown, pick(Some(category.to_owned()))));
        }
    }
    let turn = |label, on: bool| {
        let some = mods.doing.is_empty() && !mods.to_turn(on).is_empty();
        steady(label, some.then_some(Message::Mods(Do::All(on))))
    };
    let mine = mods.page == Page::Mine && mods.mine.as_ref().is_some_and(|mine| !mine.is_empty());
    let turns = mine.then(|| {
        row![turn(t!("mods_view.all_on"), true), turn(t!("mods_view.all_off"), false)].spacing(8)
    });
    row![sideways(line)].push(turns).spacing(16).align_y(Alignment::Center).into()
}

fn mine(mods: &Mods, accounts: bool) -> Part<'_> {
    let Some(mine) = &mods.mine else {
        return middle(t!("mods_view.reading_the_mods"));
    };
    if mine.is_empty() {
        return middle(t!("mods_view.no_mods_yet_find_some_under"));
    }
    list(mods.shown().into_iter().map(|entry| my_row(mods, entry, accounts)))
}

fn my_row<'a>(mods: &'a Mods, entry: &'a Mine, accounts: bool) -> Part<'a> {
    let busy = mods.is_busy(&entry.path);
    let act = |what: Do| (!busy).then_some(Message::Mods(what));
    let broken = mods.broken.get(&entry.path);
    let under = match entry.clashes.as_slice() {
        _ if broken.is_some() => {
            words(broken.map(String::as_str).unwrap_or_default(), 13.0, look::BAD)
        }
        clashes if entry.on && !clashes.is_empty() => words(
            t!("mods_view.changes_the_same_files_as", clashes = clashes.join(", ")),
            13.0,
            look::BAD,
        ),
        _ => words(t!("mods_view.by", author = entry.author), 13.0, look::INK_2),
    };
    let update = mods.newer.contains_key(&entry.path).then(|| {
        let label = if busy { t!("mods_view.working") } else { t!("mods_view.update") };
        steady(label, act(Do::Update(entry.path.clone())))
    });
    let accounts = (accounts && !entry.workshop)
        .then(|| link(t!("mods_view.accounts"), Message::AssignMod(entry.path.clone())));
    let label = if entry.on { t!("mods_view.turn_off") } else { t!("mods_view.turn_on") };
    let allowed = entry.on || broken.is_none();
    let toggle = act(Do::Toggle(entry.path.clone())).filter(|_| allowed);
    let toggle = steady(label, toggle);
    let mut buttons = row![].push(update).push(accounts);
    if entry.workshop {
        buttons = buttons.push(toggle).push(words(t!("mods_view.from_steam"), 13.0, look::INK_2));
    } else {
        let (label, does) = if entry.locked {
            (t!("mods_view.unlock"), t!("mods_view.let_this_mod_be_updated_again"))
        } else {
            (t!("mods_view.lock"), t!("mods_view.keep_this_version_the_mod_is"))
        };
        let lock = link(label, Message::Mods(Do::Lock(entry.path.clone(), !entry.locked)));
        let remove = steady(t!("mods_view.remove"), act(Do::Remove(entry.path.clone())));
        buttons = buttons.push(hint(lock, does)).push(toggle).push(remove);
    }
    let buttons = buttons.spacing(10).align_y(Alignment::Center);
    let ink = if entry.on { look::INK } else { look::INK_2 };
    let name = strong(entry.name.as_str(), 16.0).style(look::ink(ink));
    let name = row![name]
        .push((!entry.on).then(|| words(t!("mods_view.off"), 13.0, look::INK_2)))
        .push(entry.locked.then(|| words(t!("mods_view.locked"), 13.0, look::MARK)))
        .spacing(10)
        .align_y(Alignment::Center);
    line(entry.picture.as_ref(), column![name, under], buttons.into())
}

fn found(mods: &Mods) -> Part<'_> {
    let Some(listing) = &mods.listing else {
        return middle(if mods.trouble.is_some() { "" } else { t!("mods_view.looking") });
    };
    if listing.mods.is_empty() {
        return middle(t!("mods_view.nothing_matches_that"));
    }
    let turn = |label, page: i64| {
        let there = (1..=listing.pages).contains(&page);
        plain(label, there.then_some(Message::Mods(Do::Turn(page))))
    };
    let at = t!("mods_view.page_of", page = listing.page, pages = listing.pages);
    let foot = row![
        turn(t!("mods_view.previous"), listing.page - 1),
        words(at, 14.0, look::INK_2),
        turn(t!("mods_view.next"), listing.page + 1),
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
        _ if mods.doing.contains(&entry.id) => plain(t!("mods_view.installing"), None),
        entry if entry.outdated => plain(t!("mods_view.update"), get),
        entry if entry.installed => plain(t!("mods_view.installed"), None),
        _ => plain(t!("mods_view.install"), get),
    };
    let mut buttons = row![].spacing(14).align_y(Alignment::Center);
    if let Some(page) = &entry.link {
        buttons = buttons.push(link(t!("mods_view.details"), Message::Open(page.clone())));
    }
    let count = thousands(entry.downloads);
    let mut by = many!(entry.downloads, "mods_view.by_downloads", author = entry.author, count);
    if pack {
        by = many!(entry.mods, "mods_view.pack_of", count = entry.mods) + ", " + &by;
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
        let count = many!(variant.mods, "mods_view.pack_of", count = variant.mods);
        let label = look::label(variant.label.clone() + ", " + &count);
        let button = button(label.size(15))
            .padding([8, 16])
            .style(look::plain_button)
            .on_press(Message::Mods(get));
        reach(button, true)
    });
    let choice =
        row![words(t!("mods_view.which_one"), 14.0, look::INK)].extend(variants).spacing(10);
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
    let mods = tab(t!("mods_view.mods"), app.mods_open, Message::ShowMods(true));
    let news =
        (count > 0).then(|| words(many!(count, "mods_view.updates", count), 13.0, look::MARK));
    let play = !app.mods_open && !app.shots.open && !app.account.open && !app.at_home();
    let shots = tab(t!("mods_view.screenshots"), app.shots.open, Message::ShowShots);
    let tabs = row![tab(t!("mods_view.play"), play, Message::ShowMods(false))]
        .push(home::heading(app))
        .push(mods)
        .push(news)
        .push(shots);
    let tabs = tabs.push(account_view::heading(app));
    let newer = app.newer.as_ref().map(|version| {
        let said = words(t!("mods_view.launcher_is_out", version), 14.0, look::INK);
        row![said, link(t!("mods_view.update_it_now"), Message::UpdateLauncher)]
            .spacing(12)
            .align_y(Alignment::Center)
    });
    let tabs = tabs.spacing(6).align_y(Alignment::Center);
    let line = |line, high| {
        let line = container(line).padding([0, 28]).width(Length::Fill).align_y(Alignment::Center);
        line.height(Length::Fixed(high)).style(look::filled(look::PANEL))
    };
    column![line(tabs, TABS)]
        .push(servers(app).map(|servers| line(servers, SERVERS)))
        .push(newer.map(|newer| line(newer, NEWER)))
        .into()
}

/// The servers to go to, when there are several.
fn servers(app: &Launcher) -> Option<iced::widget::Row<'_, Message>> {
    let servers = app.settings.servers();
    if servers.len() < 2 {
        return None;
    }
    let switch = app.may_switch();
    let tabs = servers.into_iter().map(|address| {
        let name = look::short(app.settings.server_name(&address), 24);
        let now = app.server.as_ref() == Some(&address);
        tab(name, now, (now || switch).then_some(Message::OpenServer(address)))
    });
    let label = words(t!("mods_view.server"), 13.0, look::INK_2);
    Some(row![label, sideways(row(tabs).spacing(6))].spacing(10).align_y(Alignment::Center))
}

/// The height of [`tabs`].
pub fn high(app: &Launcher) -> f32 {
    let servers = if app.settings.servers().len() < 2 { 0.0 } else { SERVERS };
    let newer = if app.newer.is_none() { 0.0 } else { NEWER };
    TABS + servers + newer
}

const TABS: f32 = 48.0;
const SERVERS: f32 = 50.0;
const NEWER: f32 = 40.0;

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
pub mod tests {
    use iced::Size;

    use super::*;
    use crate::app::tests::{press, ready};
    use crate::keys::tests::{Window, each_look};
    use crate::mods::tests::one;
    use crate::view as window;

    /// Draws the window as it is at its least and with large text, in dark and in light.
    pub fn draw(launcher: &mut Launcher, name: &str) {
        each_look(|shade, size, look| {
            let _ = launcher.update(Message::Shade(shade));
            let theme = launcher.theme.clone();
            Window::new(window::view(launcher), size).save(&theme, &format!("mods-{name}-{look}"));
        });
    }

    /// A launcher on the Mods tab with three mods.
    fn with_mods(own: &std::path::Path) -> Launcher {
        let mut launcher = ready(own);
        launcher.mods_open = true;
        launcher.mods.mine = Some(vec![
            Mine { locked: true, ..one("Better Health Bars", "amy", &["GUI"]) },
            Mine { on: false, ..one("Crystal Wings of the Quiet Sky", "Bob", &["Wings"]) },
            one("Dragon", "Zed", &["Dragons", "Costumes"]),
        ]);
        let profile = |name: &str, mods: &[&str]| crate::profiles::Profile {
            name: name.into(),
            mods: mods.iter().map(|&one| one.to_owned()).collect(),
        };
        launcher.mods.profiles =
            vec![profile("Everyday", &["better health bars", "dragon"]), profile("Raids", &[])];
        launcher
    }

    #[test]
    fn the_installed_mods_fit_every_window() {
        let own = tempfile::tempdir().unwrap();
        let mut launcher = with_mods(own.path());
        draw(&mut launcher, "mine");
        press(&mut launcher, "Author", "mods-mine-wide");
        assert!(launcher.mods.sort == Sort::Author);
        press(&mut launcher, "Wings", "mods-author");
        assert_eq!(launcher.mods.shown().len(), 1);
        let size = Size::new(1000.0, 640.0);
        let stops = Window::new(window::view(&launcher), size).stops(false);
        press(&mut launcher, "All", "mods-category");
        let all = Window::new(window::view(&launcher), size).stops(false);
        // Lock, turn and remove of two more.
        assert_eq!(all - stops, 6);
    }

    #[test]
    fn a_mod_that_is_not_allowed_stays_off() {
        let own = tempfile::tempdir().unwrap();
        let mut launcher = with_mods(own.path());
        launcher.mods.page = Page::Mine;
        let broken = |name: &str| crate::rules::Broken {
            file: format!("{name}.tmod").into(),
            name: "x".into(),
            why: "It hides players behind the wings.".into(),
        };
        let all = vec![broken("Crystal Wings of the Quiet Sky"), broken("Dragon")];
        let _ = launcher.update(Message::Mods(Do::Broken(all, None)));
        draw(&mut launcher, "broken");
        assert!(launcher.mods.to_turn(true).is_empty(), "the wings stay off");
        assert_eq!(launcher.mods.to_turn(false).len(), 2);
        let wings = "Crystal Wings of the Quiet Sky.tmod".to_owned();
        let _ = launcher.update(Message::Mods(Do::Toggle(wings)));
        assert!(launcher.mods.doing.is_empty());
    }

    #[test]
    fn a_profile_is_saved_and_deleted() {
        let own = tempfile::tempdir().unwrap();
        let mut launcher = with_mods(own.path());
        let folder = launcher.folder();
        let _ = launcher.mods.open(folder.clone());
        launcher.mods.mine = Some(vec![one("Hat", "amy", &[])]);
        let _ = launcher.update(Message::Mods(Do::Naming("Hats".into())));
        press(&mut launcher, "Save", "mods-profile-new");
        assert_eq!(launcher.mods.trouble, None);
        assert_eq!(crate::profiles::read(&folder).unwrap().len(), 1);
        assert_eq!(launcher.mods.profile().map(|one| one.name.as_str()), Some("Hats"));
        press(&mut launcher, "Delete", "mods-profile-saved");
        assert!(launcher.mods.profiles.is_empty());
        assert!(crate::profiles::read(&folder).unwrap().is_empty());
    }

    #[test]
    fn a_site_is_sorted_and_picked_by_category() {
        let own = tempfile::tempdir().unwrap();
        let mut launcher = with_mods(own.path());
        let entry = crate::mods::Found {
            id: "amy/wings".into(),
            name: "Crystal Wings".into(),
            author: "amy".into(),
            summary: "Wings that glow.".into(),
            downloads: 1234,
            installed: false,
            outdated: false,
            variants: 0,
            mods: 0,
            link: Some("https://example.org".into()),
            image: String::new(),
            picture: None,
        };
        let categories = Vec::new();
        launcher.mods.page = Page::Hub;
        launcher.mods.site_sort = "popular";
        launcher.mods.site_categories = vec!["Costumes".into(), "GUI".into(), "Wings".into()];
        launcher.mods.listing =
            Some(crate::mods::Listing { mods: vec![entry], page: 1, pages: 1, categories });
        draw(&mut launcher, "hub");
        let size = Size::new(1000.0, 640.0);
        let mut window = Window::new(window::view(&launcher), size);
        for _ in 0..30 {
            window.tab(false);
            window.tap(iced::keyboard::key::Named::Space);
        }
        let picked = |wanted: fn(&Do) -> bool| {
            window.messages.iter().any(|one| matches!(one, Message::Mods(one) if wanted(one)))
        };
        assert!(picked(|one| matches!(one, Do::SiteSort("downloads"))));
        assert!(picked(|one| matches!(one, Do::Category(Some(name)) if name == "GUI")));
    }

    #[test]
    fn numbers_read_well() {
        assert_eq!([0, 999, 1000, 1_234_567].map(thousands), ["0", "999", "1 000", "1 234 567"]);
    }
}
