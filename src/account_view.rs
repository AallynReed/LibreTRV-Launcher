//! The Account tab as the window draws it.

use iced::widget::image::FilterMethod;
use iced::widget::{Column, center, column, container, image, row, scrollable, space, text_input};
use iced::{Alignment, Length};

use crate::account::{self, About, Act, Field, Free, Grant, Message as Do, Page, SettingUp, Spot};
use crate::app::{Launcher, Message};
use crate::look::{self, strong, words};
use crate::server::ServerInfo;
use crate::view::{Part, eye, hint, link, plain, plain_as, tab};

const NEW_PASSWORD: &str = "8 to 128 characters, and none that is easily guessed.";

fn send(message: Do) -> Message {
    Message::Account(message)
}

pub fn view(app: &Launcher) -> Part<'_> {
    let page = &app.account;
    let Some(info) = &app.info else {
        return middle(words("The server has not answered yet.", 16.0, look::INK_2).into());
    };
    if !page.codes.is_empty() {
        return codes(page);
    }
    if !info.account || page.absent {
        let said = "This server's account page is on its website alone.";
        let site = plain("Open the website", Some(Message::Open(account::website(info))));
        let said = words(said, 16.0, look::INK_2);
        return middle(column![said, site].spacing(14).align_x(Alignment::Center).into());
    }
    let Some(of) = page.of.as_deref() else {
        let said = "Sign in on the Play tab first, then see your account here.";
        return middle(words(said, 16.0, look::INK_2).into());
    };
    let body = match page.about.as_deref().filter(|_| page.is_signed_in()) {
        Some(about) => sections(app, info, of, about),
        None => prompt(app, info, of),
    };
    let said = page.said.as_ref().map(|said| note(words(said.as_str(), 14.0, look::INK).into()));
    let notes = column![said, under(page, Act::Show)].spacing(8);
    column![whose(app, of), notes, body].spacing(10).padding([16, 28]).into()
}

fn middle(part: Part<'_>) -> Part<'_> {
    center(part).padding(28).into()
}

fn note(part: Part<'_>) -> Part<'_> {
    container(part).padding([8, 14]).width(Length::Fill).style(look::filled(look::LIT)).into()
}

/// Whose account the tab shows.
fn whose<'a>(app: &'a Launcher, of: &'a str) -> Part<'a> {
    let mut names = app.accounts();
    if !names.contains(&of) {
        names.push(of);
    }
    let mut tabs = row![].spacing(6);
    for name in names {
        tabs = tabs.push(tab(app.label(name), name == of, send(Do::Of(name.to_owned()))));
    }
    let bar = scrollable::Scrollbar::new().width(4).scroller_width(4);
    let tabs = scrollable(tabs).direction(scrollable::Direction::Horizontal(bar));
    let close = app.account.is_signed_in().then(|| link("Close the account", send(Do::Leave)));
    let whole = row![container(tabs).width(Length::Fill)].push(close).spacing(16);
    whole.align_y(Alignment::Center).into()
}

/// What went wrong with `act`, when no one field is at fault.
fn under(page: &Page, act: Act) -> Option<Part<'_>> {
    let (spot, why) = page.wrong.as_ref()?;
    (*spot == Spot::Under(act)).then(|| words(why.as_str(), 14.0, look::BAD).into())
}

/// A field for `act`, which Enter does. What is wrong with it takes the place of the `hint`.
fn field<'a>(page: &'a Page, field: Field, label: String, hint: &'a str, act: Act) -> Part<'a> {
    let typed = move |typed| send(Do::Typed(field, typed));
    let input = text_input("", page.text(field))
        .id(field.id())
        .on_input_maybe(page.working.is_none().then_some(typed))
        .on_submit_maybe(page.may(act).then_some(send(Do::Do(act))))
        .secure(field.is_password())
        .padding([8, 12])
        .size(15)
        .style(look::field)
        .width(Length::Fixed(340.0));
    let below = match &page.wrong {
        Some((spot, why)) if *spot == Spot::At(field) => Some(words(why.as_str(), 13.0, look::BAD)),
        _ => (!hint.is_empty()).then(|| words(hint, 13.0, look::INK_2)),
    };
    column![words(label, 13.0, look::INK_2), input].push(below).spacing(3).into()
}

fn password(page: &Page, act: Act) -> Part<'_> {
    field(page, Field::Password, "Password".into(), "", act)
}

/// The button that does `act`.
fn does<'a>(page: &Page, act: Act, label: &'a str) -> Part<'a> {
    let label = if page.working == Some(act) { "Working" } else { label };
    plain(label, page.may(act).then_some(send(Do::Do(act))))
}

/// The button that unfolds what `act` needs, or folds it again.
fn unfolds<'a>(page: &Page, act: Act, label: &'a str) -> Part<'a> {
    let free = page.working.is_none();
    if page.unfolded == Some(act) {
        return plain_as(act.id(), "Cancel", free.then_some(send(Do::Fold)));
    }
    plain_as(act.id(), label, free.then_some(send(Do::Unfold(act))))
}

fn caption(said: &str) -> Part<'_> {
    words(said, 14.0, look::INK_2).into()
}

fn section<'a>(title: &'a str, button: Option<Part<'a>>, parts: Vec<Part<'a>>) -> Part<'a> {
    let head = row![strong(title, 17.0), space::horizontal()].push(button);
    let head = head.spacing(12).align_y(Alignment::Center);
    let whole = Column::with_children(parts).spacing(10).width(Length::Fill);
    container(column![head, whole].spacing(8))
        .padding([12, 16])
        .width(Length::Fill)
        .style(look::card)
        .into()
}

fn prompt<'a>(app: &'a Launcher, info: &ServerInfo, of: &str) -> Part<'a> {
    let page = &app.account;
    let site = link("Open the website", Message::Open(account::website(info)));
    let label = if page.working == Some(Act::Open) { "Opening" } else { "Open" };
    let mut buttons = row![does(page, Act::Open, label)].spacing(18).align_y(Alignment::Center);
    let ask: Part = match &page.asks_code {
        Some(from) => {
            let free = page.working.is_none();
            if from == "email" && free {
                buttons = buttons.push(link("Send another code", send(Do::Again)));
            }
            buttons = buttons.push(link("Back", send(Do::Leave)));
            let code = field(page, Field::Code, "Code, or a recovery code".into(), "", Act::Open);
            column![caption(&page.code_ask), code].spacing(10).into()
        }
        None => {
            buttons = buttons.push(site);
            let why = "Type this account's password to see and change it.";
            column![caption(why), password(page, Act::Open)].spacing(10).into()
        }
    };
    let card = column![strong(app.label(of), 20.0), ask]
        .push(under(page, Act::Open))
        .push(buttons)
        .spacing(12);
    let card = container(card).padding(24).width(Length::Fixed(430.0)).style(look::dialog);
    center(card).into()
}

/// The recovery codes, which are shown this once.
fn codes(page: &Page) -> Part<'_> {
    let said = page.said.as_ref().map(|said| note(words(said.as_str(), 14.0, look::INK).into()));
    let rows = page.codes.chunks(2).map(|two| {
        let two = two
            .iter()
            .map(|code| container(strong(code.as_str(), 18.0)).width(Length::Fixed(260.0)).into());
        row(two).into()
    });
    let copy = if page.copied { "Copied" } else { "Copy them" };
    let about = "If you lose your phone or your mail, one of these signs you in instead of a code. Each works once. Write them down: they are shown only now.";
    let card = column![
        strong("Keep your recovery codes", 20.0),
        words(about, 14.0, look::INK_2),
        Column::with_children(rows).spacing(8),
        row![
            plain("I have kept them", Some(send(Do::CodesKept))),
            link(copy, send(Do::CopyCodes)),
        ]
        .spacing(18)
        .align_y(Alignment::Center),
    ];
    let card = container(card.spacing(14)).padding(24).width(Length::Fixed(580.0));
    column![said, center(card.style(look::dialog))].padding([16, 28]).into()
}

fn sections<'a>(app: &'a Launcher, info: &ServerInfo, of: &'a str, about: &'a About) -> Part<'a> {
    let page = &app.account;
    let in_game = about.playing.is_some() || app.plays(of);
    let all = column![]
        .push(held(page, about))
        .push(overview(app, of, about))
        .push(logins(page, about))
        .push(name(page, about, in_game))
        .push(new_password(page))
        .push(about.two_factor_on.then(|| two_factor(page, about)))
        .push((about.mails || about.email.is_some()).then(|| email(page, about)))
        .push(about.public_profile.map(|public| privacy(page, public, about.off_boards)))
        .push(apps(page, about))
        .push(data(page))
        .push(delete(page, about))
        .push(foot(info, about))
        .spacing(10)
        .padding(iced::Padding::from([4, 4]).right(18));
    scrollable(all).style(look::scroll).width(Length::Fill).height(Length::Fill).into()
}

/// What keeps the player from something now.
fn held<'a>(page: &'a Page, about: &'a About) -> Option<Part<'a>> {
    let line = |said: String| -> Part<'a> { words(said, 14.0, look::INK).into() };
    let mut lines = Vec::new();
    if !about.approved {
        lines.push(line("Your account waits for the admin to let you in.".into()));
    }
    if let Some(at) = about.deleted_at {
        let said = format!("Your account will be deleted {}.", when(at));
        let keep = does(page, Act::Keep, "Keep my account");
        let whole = row![dated(at, said), keep].spacing(16).align_y(Alignment::Center);
        lines.push(whole.into());
    }
    lines.extend(about.restrictions.iter().map(|one| {
        line(match one.ends {
            Some(at) => format!("{}, ends {}.", one.what, when(at)),
            None => format!("{}, no end set.", one.what),
        })
    }));
    lines.extend(under(page, Act::Keep));
    (!lines.is_empty()).then(|| note(Column::with_children(lines).spacing(6).into()))
}

fn fact<'a>(label: &'a str, fact: impl Into<Part<'a>>) -> Part<'a> {
    column![words(label, 13.0, look::INK_2), fact.into()].width(Length::FillPortion(1)).into()
}

fn overview<'a>(app: &'a Launcher, of: &'a str, about: &'a About) -> Part<'a> {
    let ink = |said: String| -> Part<'a> { words(said, 15.0, look::INK).into() };
    let shown = app.revealed.contains(of);
    let login = if shown { words(of, 15.0, look::INK) } else { words("Hidden", 15.0, look::INK_2) };
    let login = row![login, eye(!shown, Message::Reveal(of.to_owned()), true)];
    let login = login.spacing(4).align_y(Alignment::Center);
    let now = match (&about.playing, about.last_login) {
        (Some(playing), _) => match &playing.place {
            Some(place) => {
                let since = span(chrono::Utc::now().timestamp() - playing.since);
                ink(format!("Playing for {since}, now in {place}"))
            }
            None => ink("Logging in".into()),
        },
        (None, Some(at)) => dated(at, format!("Last login {}", when(at))),
        (None, None) => ink("No login yet".into()),
    };
    let named = about.name.clone().unwrap_or_else(|| "Not chosen yet".into());
    let clubs = about.clubs.iter().map(|club| format!("{}, {}", club.name, club.rank));
    let clubs = clubs.collect::<Vec<_>>().join("; ");
    let clubs = if clubs.is_empty() { "None".to_owned() } else { clubs };
    let grid = column![
        row![
            fact("In-Game Name", ink(named)),
            fact("Login name", login),
            fact("Account number", ink(about.number.to_string())),
        ],
        row![
            fact("Mastery Rank", ink(about.mastery.to_string())),
            fact("Credits", ink(grouped(about.credits))),
            fact("Cubits", ink(grouped(about.cubits))),
        ],
        row![
            fact("Member since", dated(about.member_since, when(about.member_since))),
            fact("In the game", now),
            fact("Clubs", ink(clubs)),
        ],
        caption("Mastery Rank, credits and cubits are as the game last saved them."),
    ];
    section("Overview", None, vec![grid.spacing(10).into()])
}

fn logins<'a>(page: &'a Page, about: &'a About) -> Part<'a> {
    let act = Act::Everywhere;
    let mut parts = vec![caption(if about.logins.is_empty() {
        "No game login is open."
    } else {
        "Each of these lets you in to the game until it ends."
    })];
    parts.extend(about.logins.iter().map(|login| {
        let from = login.address.as_ref().map_or_else(String::new, |at| format!(" from {at}"));
        let used = match login.first_used {
            Some(at) => format!("first used {}", when(at)),
            None => "not used yet".to_owned(),
        };
        let said = format!("Made {}{from}, {used}, ends {}.", when(login.made), when(login.ends));
        words(said, 14.0, look::INK).into()
    }));
    if page.unfolded == Some(act) {
        parts.push(caption("This logs you out of the game, signs out your browsers and your other launchers, and withdraws your apps."));
        parts.push(does(page, act, "Sign out everywhere now"));
    }
    parts.extend(under(page, act));
    section("Game logins", Some(unfolds(page, act, "Sign out everywhere")), parts)
}

fn name<'a>(page: &'a Page, about: &'a About, in_game: bool) -> Part<'a> {
    let act = Act::Name;
    if let Some(at) = about.next_rename {
        let said = format!("Other players see this name. You can change it again {}.", when(at));
        return section("In-Game Name", None, vec![dated(at, said)]);
    }
    let mut parts = vec![caption(
        "Other players see this name. After a change you wait 30 days for the next, and nobody else gets the old name in that time.",
    )];
    if page.unfolded == Some(act) {
        let hint = "3 to 19 letters, digits or underscores.";
        parts.push(field(page, Field::Name, "New name".into(), hint, act));
        match &page.free {
            _ if page.wrong.is_some() => {}
            Some(Free::Asking) => parts.push(caption("Looking whether it is free.")),
            Some(Free::Yes) => parts.push(caption("That name is free.")),
            Some(Free::No { why, others }) => {
                parts.push(words(why.as_str(), 14.0, look::BAD).into());
                if !others.is_empty() {
                    let others = others
                        .iter()
                        .map(|other| link(other.as_str(), send(Do::Take(other.clone()))));
                    let free = row![caption("These are free:")].extend(others);
                    parts.push(free.spacing(14).align_y(Alignment::Center).wrap().into());
                }
            }
            None => {}
        }
        if in_game {
            parts.push(caption("This logs you out of the game."));
        }
        parts.push(does(page, act, "Change the name"));
    }
    parts.extend(under(page, act));
    section("In-Game Name", Some(unfolds(page, act, "Change name")), parts)
}

fn new_password(page: &Page) -> Part<'_> {
    let act = Act::Password;
    let mut parts = Vec::new();
    if page.unfolded == Some(act) {
        parts.push(field(page, Field::Password, "Password now".into(), "", act));
        parts.push(field(page, Field::New, "New password".into(), NEW_PASSWORD, act));
        parts.push(field(page, Field::Again, "New password again".into(), "", act));
        parts.push(caption("This logs you out of the game, signs out your browsers and your other launchers, and withdraws your apps."));
        parts.push(does(page, act, "Change the password"));
    } else {
        parts.push(caption("You type it here, on the website and in the game's login window."));
    }
    parts.extend(under(page, act));
    section("Password", Some(unfolds(page, act, "Change password")), parts)
}

fn two_factor<'a>(page: &'a Page, about: &'a About) -> Part<'a> {
    let mut parts = Vec::new();
    match &about.two_factor {
        None => parts.push(caption(
            "With 2FA, signing in asks for a code after your password, so that nobody gets in with your password alone.",
        )),
        Some(set) => {
            let from = match &about.email {
                _ if set.from == "app" => "your authenticator app".to_owned(),
                Some(email) => format!("mails to {email}"),
                None => "mails to you".to_owned(),
            };
            let left = match set.recovery {
                0 => "no recovery codes left".to_owned(),
                1 => "1 recovery code left".to_owned(),
                n => format!("{n} recovery codes left"),
            };
            let said = format!("2FA is on. Your codes come from {from}, and you have {left}.");
            parts.push(words(said, 14.0, look::INK).into());
        }
    }
    if let Some(begun) = &page.setting_up {
        parts.push(proof(page, begun));
    }
    let start = match (&page.setting_up, &about.two_factor) {
        (Some(_), _) => "Start again",
        (None, Some(_)) => "Change where codes come from",
        (None, None) => "Set up 2FA",
    };
    let mut buttons = row![unfolds(page, Act::SetUp, start)];
    if about.two_factor.is_some() {
        buttons = buttons
            .push(unfolds(page, Act::Recovery, "Get new recovery codes"))
            .push(unfolds(page, Act::TurnOff, "Turn off 2FA"));
    }
    parts.push(buttons.spacing(10).wrap().into());
    match page.unfolded {
        Some(Act::SetUp) => {
            if let Some(email) = about.email.as_ref().filter(|_| about.mails) {
                let ways = row![
                    tab("An authenticator app", !page.by_mail, send(Do::ByMail(false))),
                    tab(format!("Mails to {email}"), page.by_mail, send(Do::ByMail(true))),
                ];
                parts.push(caption("Get your codes from"));
                parts.push(ways.spacing(6).wrap().into());
            } else {
                parts
                    .push(caption("Your codes will come from an authenticator app on your phone."));
            }
            parts.push(password(page, Act::SetUp));
            parts.push(caption(
                "Turning it on signs out your browsers, your other launchers and your apps.",
            ));
            parts.push(does(page, Act::SetUp, "Go on"));
        }
        Some(Act::Recovery) => {
            parts.push(caption("The recovery codes you have stop working."));
            parts.push(password(page, Act::Recovery));
            parts.push(does(page, Act::Recovery, "Get the new codes"));
        }
        Some(Act::TurnOff) => {
            parts.push(caption("Your password alone signs you in then."));
            parts.push(password(page, Act::TurnOff));
            parts.push(does(page, Act::TurnOff, "Turn it off"));
        }
        _ => {}
    }
    for act in [Act::SetUp, Act::Recovery, Act::TurnOff] {
        parts.extend(under(page, act));
    }
    section("Two-factor sign-in (2FA)", None, parts)
}

/// The step that proves a second step: the code for the app to scan, or word of the mail.
fn proof<'a>(page: &'a Page, begun: &'a SettingUp) -> Part<'a> {
    let act = Act::TurnOn;
    let mut side = column![].spacing(10).width(Length::Fill);
    if let Some(to) = &begun.to {
        let said = format!("A code is on its way to {to}. Type it here.");
        side = side.push(words(said, 14.0, look::INK));
    }
    if let Some(key) = &begun.key {
        let said = if begun.picture.is_some() {
            "Scan this with your authenticator app, or type this key into it, then type the code it shows."
        } else {
            "Type this key into your authenticator app, then type the code it shows."
        };
        let copy = if page.copied { "Copied" } else { "Copy the key" };
        side = side
            .push(words(said, 14.0, look::INK))
            .push(strong(key.as_str(), 16.0))
            .push(link(copy, send(Do::CopyKey)));
    }
    let side = side
        .push(field(page, Field::SetUp, "Code".into(), "", act))
        .push(does(page, act, "Turn on 2FA"))
        .push(under(page, act));
    let picture = begun.picture.as_ref().map(|(picture, dots)| {
        let wide = Length::Fixed(*dots as f32 * 4.0);
        image(picture.clone()).filter_method(FilterMethod::Nearest).width(wide).height(wide)
    });
    row![].push(picture).push(side).spacing(20).into()
}

fn email<'a>(page: &'a Page, about: &'a About) -> Part<'a> {
    let act = Act::Email;
    let mut parts = vec![match &about.email {
        Some(email) => {
            let said = format!("Your address is {email}. Only the admin sees it.");
            words(said, 14.0, look::INK).into()
        }
        None => caption("Your account has no address yet. Only the admin will see it."),
    }];
    if let Some(to) = &about.proving {
        let said = format!("A code is on its way to {to}. Type it here to use that address.");
        parts.push(words(said, 14.0, look::INK).into());
        let hint = "6 digits. It works for 15 minutes.";
        parts.push(field(page, Field::Proof, "Code".into(), hint, Act::Prove));
        parts.push(does(page, Act::Prove, "Use this address"));
        parts.extend(under(page, Act::Prove));
    }
    if page.unfolded == Some(act) {
        let hint = "We mail a code there to check that it is yours.";
        parts.push(field(page, Field::Email, "New address".into(), hint, act));
        parts.push(password(page, act));
        parts.push(does(page, act, "Mail me a code"));
    }
    parts.extend(under(page, act));
    let label = if about.email.is_some() { "Change address" } else { "Add an address" };
    section("Email", about.mails.then(|| unfolds(page, act, label)), parts)
}

/// What others see of the player outside the game.
fn privacy(page: &Page, public: bool, off: bool) -> Part<'_> {
    let (profile, boards) = (Act::Profile(!public), Act::OffBoards(!off));
    let shown =
        if public { "Anyone may see your profile." } else { "Nobody else sees your profile." };
    let listed =
        if off { "Public leaderboards leave you off." } else { "Public leaderboards show you." };
    let line = |id, said, act, label| {
        row![
            container(caption(said)).width(Length::Fill),
            plain_as(String::from(id), label, page.may(act).then_some(send(Do::Do(act))))
        ]
        .spacing(16)
        .align_y(Alignment::Center)
        .into()
    };
    let mut parts = vec![
        caption(
            "Your profile is your In-Game Name, account number, classes, mastery, power rank and club. The leaderboards in the game always have you.",
        ),
        line(
            "account-profile",
            shown,
            profile,
            if public { "Hide it" } else { "Show it to anyone" },
        ),
        line("account-boards", listed, boards, if off { "Put me on them" } else { "Leave me off" }),
    ];
    parts.extend(under(page, profile));
    parts.extend(under(page, boards));
    section("Privacy", None, parts)
}

fn apps<'a>(page: &'a Page, about: &'a About) -> Part<'a> {
    let mut parts = vec![caption(if about.apps.is_empty() {
        "No app may read your data."
    } else {
        "You let these apps read your data."
    })];
    parts.extend(about.apps.iter().map(|grant| app_row(page, grant)));
    section("Apps", None, parts)
}

fn app_row<'a>(page: &'a Page, grant: &'a Grant) -> Part<'a> {
    let act = Act::Withdraw(grant.app);
    let used = match grant.last_used {
        Some(at) => format!("last used {}", when(at)),
        None => "not used yet".to_owned(),
    };
    let said = format!("Allowed {}, {used}.", when(grant.allowed));
    let about = column![
        strong(grant.name.as_str(), 15.0),
        words(format!("May see: {}", grant.sees.join("; ")), 13.0, look::INK_2),
        words(said, 13.0, look::INK_2),
    ];
    let head = row![about.width(Length::Fill), unfolds(page, act, "Withdraw")];
    let sure = (page.unfolded == Some(act)).then(|| {
        let said = caption("A withdrawn app can read nothing more.");
        row![said, does(page, act, "Withdraw it")].spacing(16).align_y(Alignment::Center)
    });
    let head = head.spacing(16).align_y(Alignment::Center);
    column![head].push(sure).push(under(page, act)).spacing(8).into()
}

fn data(page: &Page) -> Part<'_> {
    let about = "Save your characters, items, currency, clubs and logins as a JSON file, without friends, trades and moderation records.";
    let mut parts = vec![caption(about)];
    parts.extend(under(page, Act::Data));
    section("Your data", Some(does(page, Act::Data, "Save my data")), parts)
}

fn delete<'a>(page: &'a Page, about: &'a About) -> Part<'a> {
    let act = Act::Delete;
    let title = "Delete account";
    if let Some(at) = about.deleted_at {
        let said = format!(
            "Your account will be deleted {}, once you are out of the game. Until then it works as before.",
            when(at)
        );
        let press = page.may(Act::Keep).then_some(send(Do::Do(Act::Keep)));
        let keep = plain_as(act.id(), "Keep my account", press);
        return section(title, Some(keep), vec![dated(at, said)]);
    }
    if !about.restrictions.is_empty() {
        let said = "Your characters, items and login are erased for good. You can delete it once your restrictions end.";
        return section(title, None, vec![caption(said)]);
    }
    let mut parts = vec![caption(
        "Your characters, items and login are erased for good, 7 days after you ask. You can change your mind until then.",
    )];
    if page.unfolded == Some(act) {
        parts.push(password(page, act));
        if let Some(from) = page.deletes_with() {
            let hint = "From your authenticator app, or a recovery code.";
            let hint = if from == "email" { "From your mail, or a recovery code." } else { hint };
            let code = field(page, Field::Code, "Code".into(), hint, act);
            let mail = (from == "email").then(|| does(page, Act::DeleteCode, "Mail me a code"));
            parts.push(code);
            parts.extend(mail);
            parts.extend(under(page, Act::DeleteCode));
        }
        let confirm = format!("Type {} to confirm", about.called);
        parts.push(field(page, Field::Confirm, confirm, "", act));
        parts.push(caption(
            "Currency, trade and club records stay under your account number, without your name.",
        ));
        parts.push(does(page, act, "Delete my account"));
    }
    parts.extend(under(page, act));
    section(title, Some(unfolds(page, act, "Delete this account")), parts)
}

fn foot<'a>(info: &ServerInfo, about: &'a About) -> Part<'a> {
    let site = info.login.trim_end_matches('/');
    let pages = about.pages.iter().filter(|page| page.path.starts_with('/'));
    let pages = pages.map(|page| link(&page.title, Message::Open(format!("{site}{}", page.path))));
    let site = link("Open the website", Message::Open(account::website(info)));
    row![site].extend(pages).spacing(18).wrap().into()
}

/// `said`, with the day and the time of `at` under the mouse.
fn dated<'a>(at: i64, said: String) -> Part<'a> {
    let said = words(said, 15.0, look::INK).into();
    let day = chrono::DateTime::from_timestamp(at, 0).map(|day| day.with_timezone(&chrono::Local));
    match day {
        Some(day) => hint(said, day.format("%-d %B %Y, %H:%M").to_string()),
        None => said,
    }
}

/// `at` beside now.
fn when(at: i64) -> String {
    beside(at, chrono::Utc::now().timestamp())
}

fn beside(at: i64, now: i64) -> String {
    match at - now {
        1.. => format!("in {}", span(at - now)),
        -59..=0 => "just now".to_owned(),
        _ => format!("{} ago", span(now - at)),
    }
}

/// `seconds` in their largest unit, to the nearest.
fn span(seconds: i64) -> String {
    const HOUR: i64 = 60;
    const DAY: i64 = 24 * HOUR;
    let units =
        [(365 * DAY, "year"), (30 * DAY, "month"), (DAY, "day"), (HOUR, "hour"), (1, "minute")];
    let minutes = seconds / 60;
    let Some((size, unit)) = units.into_iter().find(|&(size, _)| minutes >= size) else {
        return "less than a minute".to_owned();
    };
    let count = (minutes + size / 2) / size;
    let plural = if count == 1 { "" } else { "s" };
    format!("{count} {unit}{plural}")
}

/// `n` with its thousands apart.
fn grouped(n: i64) -> String {
    let digits = n.max(0).to_string();
    let mut out = String::new();
    for (at, digit) in digits.chars().enumerate() {
        if at > 0 && (digits.len() - at).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

/// The tab itself, once the server has answered.
pub fn heading(app: &Launcher) -> Option<Part<'_>> {
    app.info.as_ref().map(|_| tab("Account", app.account.open, send(Do::Show)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_read_well() {
        let day = 24 * 3600;
        for (at, text) in [
            (0, "just now"),
            (-59, "just now"),
            (-60, "1 minute ago"),
            (-3 * 3600, "3 hours ago"),
            (30, "in less than a minute"),
            (7 * day - 5, "in 7 days"),
            (-40 * day, "1 month ago"),
            (-800 * day, "2 years ago"),
        ] {
            assert_eq!(beside(1_000_000_000 + at, 1_000_000_000), text);
        }
        assert_eq!([0, 1234, 1_234_567].map(grouped), ["0", "1,234", "1,234,567"]);
    }
}
