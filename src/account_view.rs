//! The Account tab as the window draws it.

use iced::widget::image::FilterMethod;
use iced::widget::{Column, center, column, container, image, row, scrollable, space, text_input};
use iced::{Alignment, Length};

use crate::account::{
    self, About, Act, Device, Field, Free, Grant, Message as Do, Page, SettingUp, Spot,
};
use crate::app::{Launcher, Message};
use crate::look::{self, strong, words};
use crate::server::ServerInfo;
use crate::view::{Part, eye, hint, link, plain, plain_as, tab};

fn send(message: Do) -> Message {
    Message::Account(message)
}

pub fn view(app: &Launcher) -> Part<'_> {
    let page = &app.account;
    let Some(info) = &app.info else {
        return middle(
            words(t!("account_view.the_server_has_not_answered_yet"), 16.0, look::INK_2).into(),
        );
    };
    if !page.codes.is_empty() {
        return codes(page);
    }
    if !info.account || page.absent {
        let said = t!("account_view.this_servers_account_page_is_on");
        let site =
            plain(t!("account_view.open_the_website"), Some(Message::Open(account::website(info))));
        let said = words(said, 16.0, look::INK_2);
        return middle(column![said, site].spacing(14).align_x(Alignment::Center).into());
    }
    let Some(of) = page.of.as_deref() else {
        let said = t!("account_view.sign_in_on_the_play_tab");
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
    let close = app
        .account
        .is_signed_in()
        .then(|| link(t!("account_view.close_the_account"), send(Do::Leave)));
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
        .font(look::font())
        .width(Length::Fixed(340.0));
    let below = match &page.wrong {
        Some((spot, why)) if *spot == Spot::At(field) => Some(words(why.as_str(), 13.0, look::BAD)),
        _ => (!hint.is_empty()).then(|| words(hint, 13.0, look::INK_2)),
    };
    column![words(label, 13.0, look::INK_2), input].push(below).spacing(3).into()
}

fn password(page: &Page, act: Act) -> Part<'_> {
    field(page, Field::Password, t!("account_view.password").into(), "", act)
}

/// The button that does `act`.
fn does<'a>(page: &Page, act: Act, label: &'a str) -> Part<'a> {
    let label = if page.working == Some(act) { t!("account_view.working") } else { label };
    plain(label, page.may(act).then_some(send(Do::Do(act))))
}

/// The button that unfolds what `act` needs, or folds it again.
fn unfolds<'a>(page: &Page, act: Act, label: &'a str) -> Part<'a> {
    let free = page.working.is_none();
    if page.unfolded == Some(act) {
        return plain_as(act.id(), t!("account_view.cancel"), free.then_some(send(Do::Fold)));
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
    let site = link(t!("account_view.open_the_website"), Message::Open(account::website(info)));
    let label = if page.working == Some(Act::Open) {
        t!("account_view.opening")
    } else {
        t!("account_view.open")
    };
    let mut buttons = row![does(page, Act::Open, label)].spacing(18).align_y(Alignment::Center);
    let ask: Part = match &page.asks_code {
        Some(from) => {
            let free = page.working.is_none();
            if from == "email" && free {
                buttons = buttons.push(link(t!("account_view.send_another_code"), send(Do::Again)));
            }
            buttons = buttons.push(link(t!("account_view.back"), send(Do::Leave)));
            let code = field(
                page,
                Field::Code,
                t!("account_view.code_or_a_recovery_code").into(),
                "",
                Act::Open,
            );
            column![caption(&page.code_ask), code].spacing(10).into()
        }
        None => {
            buttons = buttons.push(site);
            let why = t!("account_view.type_this_accounts_password_to_see");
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
    let copy = if page.copied { t!("account_view.copied") } else { t!("account_view.copy_them") };
    let about = t!("account_view.if_you_lose_your_phone_or");
    let card = column![
        strong(t!("account_view.keep_your_recovery_codes"), 20.0),
        words(about, 14.0, look::INK_2),
        Column::with_children(rows).spacing(8),
        row![
            plain(t!("account_view.i_have_kept_them"), Some(send(Do::CodesKept))),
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
        .push(match &about.devices {
            Some(devices) => signed_in(page, devices),
            None => logins(page, about),
        })
        .push(about.has("name_change").then(|| name(page, about, in_game)))
        .push(new_password(page))
        .push(about.two_factor_on.then(|| two_factor(page, about)))
        .push((about.mails || about.email.is_some()).then(|| email(page, about)))
        .push(about.public_profile.map(|public| privacy(page, public, about.off_boards)))
        .push(apps(page, about))
        .push(about.history.as_deref().map(history))
        .push(about.has("data_download").then(|| data(page)))
        .push(about.has("account_deletion").then(|| delete(page, about)))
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
        lines.push(line(t!("account_view.your_account_waits_for_the_admin").into()));
    }
    if let Some(at) = about.deleted_at {
        let said = t!("account_view.your_account_will_be_deleted", at = when(at));
        let keep = does(page, Act::Keep, t!("account_view.keep_my_account"));
        let whole = row![dated(at, said), keep].spacing(16).align_y(Alignment::Center);
        lines.push(whole.into());
    }
    lines.extend(about.restrictions.iter().map(|one| {
        line(match one.ends {
            Some(at) => t!("account_view.restricted_until", what = one.what, at = when(at)),
            None => t!("account_view.restricted", what = one.what),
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
    let login = if shown {
        words(of, 15.0, look::INK)
    } else {
        words(t!("account_view.hidden"), 15.0, look::INK_2)
    };
    let login = row![login, eye(!shown, Message::Reveal(of.to_owned()), true)];
    let login = login.spacing(4).align_y(Alignment::Center);
    let now = match (&about.playing, about.last_login) {
        (Some(playing), _) => match &playing.place {
            Some(place) => {
                let since = span(chrono::Utc::now().timestamp() - playing.since);
                ink(t!("account_view.playing_for_now_in", since, place))
            }
            None => ink(t!("account_view.logging_in").into()),
        },
        (None, Some(at)) => dated(at, t!("account_view.last_login", at = when(at))),
        (None, None) => ink(t!("account_view.no_login_yet").into()),
    };
    let named = about.name.clone().unwrap_or_else(|| t!("account_view.not_chosen_yet").into());
    let clubs = about.clubs.iter().map(|club| format!("{}, {}", club.name, club.rank));
    let clubs = clubs.collect::<Vec<_>>().join("; ");
    let clubs = if clubs.is_empty() { t!("account_view.none").to_owned() } else { clubs };
    let grid = column![
        row![
            fact(t!("account_view.in_game_name"), ink(named)),
            fact(t!("account_view.login_name"), login),
            fact(t!("account_view.account_number"), ink(about.number.to_string())),
        ],
        row![
            fact(t!("account_view.mastery_rank"), ink(about.mastery.to_string())),
            fact(t!("account_view.credits"), ink(grouped(about.credits))),
            fact(t!("account_view.cubits"), ink(grouped(about.cubits))),
        ],
        row![
            fact(
                t!("account_view.member_since"),
                dated(about.member_since, when(about.member_since))
            ),
            fact(t!("account_view.in_the_game"), now),
            fact(t!("account_view.clubs"), ink(clubs)),
        ],
        caption(t!("account_view.mastery_rank_credits_and_cubits_are")),
    ];
    section(t!("account_view.overview"), None, vec![grid.spacing(10).into()])
}

/// What is signed in, each with its way out.
fn signed_in<'a>(page: &'a Page, devices: &'a [Device]) -> Part<'a> {
    let act = Act::Everywhere;
    let mut parts = vec![caption(t!("account_view.these_are_signed_in"))];
    if page.unfolded == Some(act) {
        parts.push(caption(t!("account_view.this_logs_you_out_of_the")));
        parts.push(does(page, act, t!("account_view.sign_out_everywhere_now")));
    }
    parts.extend(under(page, act));
    parts.extend(devices.iter().map(|device| device_row(page, device)));
    parts.extend(under(page, Act::End));
    section(
        t!("account_view.your_devices"),
        Some(unfolds(page, act, t!("account_view.sign_out_everywhere"))),
        parts,
    )
}

fn device_row<'a>(page: &'a Page, device: &'a Device) -> Part<'a> {
    let name = match device.kind.as_str() {
        "game" => t!("account_view.the_game").to_owned(),
        "launcher" if device.is_kept() && page.kept.as_ref() == Some(&device.id) => {
            t!("account_view.this_launcher").to_owned()
        }
        "launcher" if device.is_kept() => t!("account_view.a_launcher_that_stays").to_owned(),
        "launcher" => t!("account_view.the_account_page_in_a_launcher").to_owned(),
        _ => capital(&device.name),
    };
    let since = when(device.signed_in);
    let said = match (device.ends, &device.address) {
        (Some(ends), from) => {
            let used = match device.last_used {
                Some(at) => t!("account_view.first_used", at = when(at)),
                None => t!("account_view.not_used_yet").to_owned(),
            };
            let ends = when(ends);
            match from {
                Some(from) => t!("account_view.login_made_from", made = since, from, used, ends),
                None => t!("account_view.login_made", made = since, used, ends),
            }
        }
        (None, from) => {
            let used = when(device.last_used.unwrap_or(device.signed_in));
            match from {
                Some(from) => t!("account_view.signed_in_from", since, from, used),
                None => t!("account_view.signed_in", since, used),
            }
        }
    };
    let out: Part = if device.here {
        caption(t!("account_view.this_page"))
    } else {
        let ending = page.working == Some(Act::End) && page.ending.as_ref() == Some(&device.id);
        let label =
            if ending { t!("account_view.working") } else { t!("account_view.sign_it_out") };
        let press = page.may(Act::End).then(|| send(Do::End(device.id.clone())));
        plain_as(format!("account device {}", device.id), label, press)
    };
    let about = column![strong(name, 15.0), words(said, 13.0, look::INK_2)];
    row![about.width(Length::Fill), out].spacing(16).align_y(Alignment::Center).into()
}

fn history(all: &[account::Happening]) -> Part<'_> {
    let mut parts = vec![caption(if all.is_empty() {
        t!("account_view.nothing_has_happened")
    } else {
        t!("account_view.what_happened_last")
    })];
    parts.extend(all.iter().map(|one| {
        let at = container(words(when(one.at), 14.0, look::INK_2)).width(Length::Fixed(170.0));
        let says = words(one.says.as_str(), 14.0, look::INK).width(Length::Fill);
        row![at, says].spacing(12).into()
    }));
    section(t!("account_view.security_history"), None, parts)
}

/// `text` with its first letter large.
fn capital(text: &str) -> String {
    let mut letters = text.chars();
    letters.next().into_iter().flat_map(char::to_uppercase).chain(letters).collect()
}

fn logins<'a>(page: &'a Page, about: &'a About) -> Part<'a> {
    let act = Act::Everywhere;
    let mut parts = vec![caption(if about.logins.is_empty() {
        t!("account_view.no_game_login_is_open")
    } else {
        t!("account_view.each_of_these_lets_you_in")
    })];
    parts.extend(about.logins.iter().map(|login| {
        let used = match login.first_used {
            Some(at) => t!("account_view.first_used", at = when(at)),
            None => t!("account_view.not_used_yet").to_owned(),
        };
        let (made, ends) = (when(login.made), when(login.ends));
        let said = match &login.address {
            Some(from) => t!("account_view.login_made_from", made, from, used, ends),
            None => t!("account_view.login_made", made, used, ends),
        };
        words(said, 14.0, look::INK).into()
    }));
    if page.unfolded == Some(act) {
        parts.push(caption(t!("account_view.this_logs_you_out_of_the")));
        parts.push(does(page, act, t!("account_view.sign_out_everywhere_now")));
    }
    parts.extend(under(page, act));
    section(
        t!("account_view.game_logins"),
        Some(unfolds(page, act, t!("account_view.sign_out_everywhere"))),
        parts,
    )
}

fn name<'a>(page: &'a Page, about: &'a About, in_game: bool) -> Part<'a> {
    let act = Act::Name;
    if let Some(at) = about.next_rename {
        let said = t!("account_view.other_players_see_this_name_you", at = when(at));
        return section(t!("account_view.in_game_name"), None, vec![dated(at, said)]);
    }
    let mut parts = vec![caption(t!("account_view.other_players_see_this_name_after"))];
    if page.unfolded == Some(act) {
        let hint = t!("account_view.name_rule");
        parts.push(field(page, Field::Name, t!("account_view.new_name").into(), hint, act));
        match &page.free {
            _ if page.wrong.is_some() => {}
            Some(Free::Asking) => {
                parts.push(caption(t!("account_view.looking_whether_it_is_free")))
            }
            Some(Free::Yes) => parts.push(caption(t!("account_view.that_name_is_free"))),
            Some(Free::No { why, others }) => {
                parts.push(words(why.as_str(), 14.0, look::BAD).into());
                if !others.is_empty() {
                    let others = others
                        .iter()
                        .map(|other| link(other.as_str(), send(Do::Take(other.clone()))));
                    let free = row![caption(t!("account_view.these_are_free"))].extend(others);
                    parts.push(free.spacing(14).align_y(Alignment::Center).wrap().into());
                }
            }
            None => {}
        }
        if in_game {
            parts.push(caption(t!("account_view.this_logs_you_out")));
        }
        parts.push(does(page, act, t!("account_view.change_the_name")));
    }
    parts.extend(under(page, act));
    section(
        t!("account_view.in_game_name"),
        Some(unfolds(page, act, t!("account_view.change_name"))),
        parts,
    )
}

fn new_password(page: &Page) -> Part<'_> {
    let act = Act::Password;
    let mut parts = Vec::new();
    if page.unfolded == Some(act) {
        parts.push(field(page, Field::Password, t!("account_view.password_now").into(), "", act));
        parts.push(field(
            page,
            Field::New,
            t!("account_view.new_password").into(),
            t!("account_view.password_rule"),
            act,
        ));
        parts.push(field(
            page,
            Field::Again,
            t!("account_view.new_password_again").into(),
            "",
            act,
        ));
        parts.push(caption(t!("account_view.this_logs_you_out_of_the")));
        parts.push(does(page, act, t!("account_view.change_the_password")));
    } else {
        parts.push(caption(t!("account_view.you_type_it_here_on_the")));
    }
    parts.extend(under(page, act));
    section(
        t!("account_view.password"),
        Some(unfolds(page, act, t!("account_view.change_password"))),
        parts,
    )
}

fn two_factor<'a>(page: &'a Page, about: &'a About) -> Part<'a> {
    let mut parts = Vec::new();
    match &about.two_factor {
        None => parts.push(caption(t!("account_view.about_2fa"))),
        Some(set) => {
            let from = match &about.email {
                _ if set.from == "app" => t!("account_view.from_your_app").to_owned(),
                Some(email) => t!("account_view.from_mails_to", email),
                None => t!("account_view.from_mails_to_you").to_owned(),
            };
            let left = match set.recovery {
                0 => t!("account_view.no_recovery_codes_left").to_owned(),
                count => many!(count, "account_view.recovery_codes_left", count),
            };
            let said = t!("account_view.about_2fa_on", from, left);
            parts.push(words(said, 14.0, look::INK).into());
        }
    }
    if let Some(begun) = &page.setting_up {
        parts.push(proof(page, begun));
    }
    let start = match (&page.setting_up, &about.two_factor) {
        (Some(_), _) => t!("account_view.start_again"),
        (None, Some(_)) => t!("account_view.change_where_codes_come_from"),
        (None, None) => t!("account_view.set_up_2fa"),
    };
    let mut buttons = row![unfolds(page, Act::SetUp, start)];
    if about.two_factor.is_some() {
        buttons = buttons
            .push(unfolds(page, Act::Recovery, t!("account_view.get_new_recovery_codes")))
            .push(unfolds(page, Act::TurnOff, t!("account_view.turn_off_2fa")));
    }
    parts.push(buttons.spacing(10).wrap().into());
    match page.unfolded {
        Some(Act::SetUp) => {
            if let Some(email) = about.email.as_ref().filter(|_| about.mails) {
                let ways = row![
                    tab(
                        t!("account_view.an_authenticator_app"),
                        !page.by_mail,
                        send(Do::ByMail(false))
                    ),
                    tab(t!("account_view.mails_to", email), page.by_mail, send(Do::ByMail(true))),
                ];
                parts.push(caption(t!("account_view.get_your_codes_from")));
                parts.push(ways.spacing(6).wrap().into());
            } else {
                parts.push(caption(t!("account_view.your_codes_will_come_from_an")));
            }
            parts.push(password(page, Act::SetUp));
            parts.push(caption(t!("account_view.turning_it_on_signs_out_your")));
            parts.push(does(page, Act::SetUp, t!("account_view.go_on")));
        }
        Some(Act::Recovery) => {
            parts.push(caption(t!("account_view.the_recovery_codes_you_have_stop")));
            parts.push(password(page, Act::Recovery));
            parts.push(does(page, Act::Recovery, t!("account_view.get_the_new_codes")));
        }
        Some(Act::TurnOff) => {
            parts.push(caption(t!("account_view.your_password_alone_signs_you_in")));
            parts.push(password(page, Act::TurnOff));
            parts.push(does(page, Act::TurnOff, t!("account_view.turn_it_off")));
        }
        _ => {}
    }
    for act in [Act::SetUp, Act::Recovery, Act::TurnOff] {
        parts.extend(under(page, act));
    }
    section(t!("account_view.two_factor_sign_in_2fa"), None, parts)
}

/// The step that proves a second step: the code for the app to scan, or word of the mail.
fn proof<'a>(page: &'a Page, begun: &'a SettingUp) -> Part<'a> {
    let act = Act::TurnOn;
    let mut side = column![].spacing(10).width(Length::Fill);
    if let Some(to) = &begun.to {
        let said = t!("account_view.a_code_is_on_its_way", to);
        side = side.push(words(said, 14.0, look::INK));
    }
    if let Some(key) = &begun.key {
        let said = if begun.picture.is_some() {
            t!("account_view.scan_this_with_your_authenticator_app")
        } else {
            t!("account_view.type_this_key_into_your_authenticator")
        };
        let copy =
            if page.copied { t!("account_view.copied") } else { t!("account_view.copy_the_key") };
        side = side
            .push(words(said, 14.0, look::INK))
            .push(strong(key.as_str(), 16.0))
            .push(link(copy, send(Do::CopyKey)));
    }
    let side = side
        .push(field(page, Field::SetUp, t!("account_view.code").into(), "", act))
        .push(does(page, act, t!("account_view.turn_on_2fa")))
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
            let said = t!("account_view.your_address_is_only_the_admin", email);
            words(said, 14.0, look::INK).into()
        }
        None => caption(t!("account_view.your_account_has_no_address_yet")),
    }];
    if let Some(to) = &about.proving {
        let said = t!("account_view.a_code_to_the_new_address", to);
        parts.push(words(said, 14.0, look::INK).into());
        let hint = t!("account_view.digits_for_15_minutes");
        parts.push(field(page, Field::Proof, t!("account_view.code").into(), hint, Act::Prove));
        parts.push(does(page, Act::Prove, t!("account_view.use_this_address")));
        parts.extend(under(page, Act::Prove));
    }
    if page.unfolded == Some(act) {
        let hint = t!("account_view.we_mail_a_code_there_to");
        parts.push(field(page, Field::Email, t!("account_view.new_address").into(), hint, act));
        parts.push(password(page, act));
        parts.push(does(page, act, t!("account_view.mail_me_a_code")));
    }
    parts.extend(under(page, act));
    let label = if about.email.is_some() {
        t!("account_view.change_address")
    } else {
        t!("account_view.add_an_address")
    };
    section(t!("account_view.email"), about.mails.then(|| unfolds(page, act, label)), parts)
}

/// What others see of the player outside the game.
fn privacy(page: &Page, public: bool, off: bool) -> Part<'_> {
    let (profile, boards) = (Act::Profile(!public), Act::OffBoards(!off));
    let shown = if public {
        t!("account_view.anyone_may_see_your_profile")
    } else {
        t!("account_view.nobody_else_sees_your_profile")
    };
    let listed = if off {
        t!("account_view.public_leaderboards_leave_you_off")
    } else {
        t!("account_view.public_leaderboards_show_you")
    };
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
        caption(t!("account_view.your_profile_is_your_in_game")),
        line(
            "account-profile",
            shown,
            profile,
            if public { t!("account_view.hide_it") } else { t!("account_view.show_it_to_anyone") },
        ),
        line(
            "account-boards",
            listed,
            boards,
            if off { t!("account_view.put_me_on_them") } else { t!("account_view.leave_me_off") },
        ),
    ];
    parts.extend(under(page, profile));
    parts.extend(under(page, boards));
    section(t!("account_view.privacy"), None, parts)
}

fn apps<'a>(page: &'a Page, about: &'a About) -> Part<'a> {
    let mut parts = vec![caption(if about.apps.is_empty() {
        t!("account_view.no_app_may_read_your_data")
    } else {
        t!("account_view.you_let_these_apps_read_your")
    })];
    parts.extend(about.apps.iter().map(|grant| app_row(page, grant)));
    section(t!("account_view.apps"), None, parts)
}

fn app_row<'a>(page: &'a Page, grant: &'a Grant) -> Part<'a> {
    let act = Act::Withdraw(grant.app);
    let used = match grant.last_used {
        Some(at) => t!("account_view.last_used", at = when(at)),
        None => t!("account_view.not_used_yet").to_owned(),
    };
    let said = t!("account_view.allowed", allowed = when(grant.allowed), used);
    let about = column![
        strong(grant.name.as_str(), 15.0),
        words(t!("account_view.may_see", sees = grant.sees.join("; ")), 13.0, look::INK_2),
        words(said, 13.0, look::INK_2),
    ];
    let head = row![about.width(Length::Fill), unfolds(page, act, t!("account_view.withdraw"))];
    let sure = (page.unfolded == Some(act)).then(|| {
        let said = caption(t!("account_view.a_withdrawn_app_can_read_nothing"));
        row![said, does(page, act, t!("account_view.withdraw_it"))]
            .spacing(16)
            .align_y(Alignment::Center)
    });
    let head = head.spacing(16).align_y(Alignment::Center);
    column![head].push(sure).push(under(page, act)).spacing(8).into()
}

fn data(page: &Page) -> Part<'_> {
    let about = t!("account_view.save_your_characters_items_currency_clubs");
    let mut parts = vec![caption(about)];
    parts.extend(under(page, Act::Data));
    section(
        t!("account_view.your_data"),
        Some(does(page, Act::Data, t!("account_view.save_my_data"))),
        parts,
    )
}

fn delete<'a>(page: &'a Page, about: &'a About) -> Part<'a> {
    let act = Act::Delete;
    let title = t!("account_view.delete_account");
    if let Some(at) = about.deleted_at {
        let said = t!("account_view.your_account_will_be_deleted_once", at = when(at));
        let press = page.may(Act::Keep).then_some(send(Do::Do(Act::Keep)));
        let keep = plain_as(act.id(), t!("account_view.keep_my_account"), press);
        return section(title, Some(keep), vec![dated(at, said)]);
    }
    if !about.restrictions.is_empty() {
        let said = t!("account_view.your_characters_items_and_login_are");
        return section(title, None, vec![caption(said)]);
    }
    let mut parts = vec![caption(t!("account_view.erased_after_7_days"))];
    if page.unfolded == Some(act) {
        parts.push(password(page, act));
        if let Some(from) = page.deletes_with() {
            let hint = t!("account_view.from_your_authenticator_app_or_a");
            let hint = if from == "email" {
                t!("account_view.from_your_mail_or_a_recovery")
            } else {
                hint
            };
            let code = field(page, Field::Code, t!("account_view.code").into(), hint, act);
            let mail = (from == "email")
                .then(|| does(page, Act::DeleteCode, t!("account_view.mail_me_a_code")));
            parts.push(code);
            parts.extend(mail);
            parts.extend(under(page, Act::DeleteCode));
        }
        let confirm = t!("account_view.type_to_confirm", called = about.called);
        parts.push(field(page, Field::Confirm, confirm, "", act));
        parts.push(caption(t!("account_view.currency_trade_and_club_records_stay")));
        parts.push(does(page, act, t!("account_view.delete_my_account")));
    }
    parts.extend(under(page, act));
    section(title, Some(unfolds(page, act, t!("account_view.delete_this_account"))), parts)
}

fn foot<'a>(info: &ServerInfo, about: &'a About) -> Part<'a> {
    let site = info.login.trim_end_matches('/');
    let pages = about.pages.iter().filter(|page| page.path.starts_with('/'));
    let pages = pages.map(|page| link(&page.title, Message::Open(format!("{site}{}", page.path))));
    let site = link(t!("account_view.open_the_website"), Message::Open(account::website(info)));
    row![site].extend(pages).spacing(18).wrap().into()
}

/// `said`, with the day and the time of `at` under the mouse.
fn dated<'a>(at: i64, said: String) -> Part<'a> {
    let said = words(said, 15.0, look::INK).into();
    let day = chrono::DateTime::from_timestamp(at, 0).map(|day| day.with_timezone(&chrono::Local));
    match day {
        Some(day) => hint(said, day.format(t!("account_view.date")).to_string()),
        None => said,
    }
}

/// `at` beside now.
fn when(at: i64) -> String {
    beside(at, chrono::Utc::now().timestamp())
}

fn beside(at: i64, now: i64) -> String {
    match at - now {
        1.. => t!("account_view.in_time", span = span(at - now)),
        -59..=0 => t!("account_view.just_now").to_owned(),
        _ => t!("account_view.ago", span = span(now - at)),
    }
}

/// `seconds` in their largest unit, to the nearest.
fn span(seconds: i64) -> String {
    const HOUR: i64 = 60;
    const DAY: i64 = 24 * HOUR;
    let minutes = seconds / 60;
    let units = [365 * DAY, 30 * DAY, DAY, HOUR, 1];
    let Some(size) = units.into_iter().find(|size| minutes >= *size) else {
        return t!("account_view.less_than_a_minute").to_owned();
    };
    let count = (minutes + size / 2) / size;
    match size {
        1 => many!(count, "account_view.minutes", count),
        HOUR => many!(count, "account_view.hours", count),
        DAY => many!(count, "account_view.days", count),
        size if size == 30 * DAY => many!(count, "account_view.months", count),
        _ => many!(count, "account_view.years", count),
    }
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
    app.info.as_ref().map(|_| tab(t!("account_view.account"), app.account.open, send(Do::Show)))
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
